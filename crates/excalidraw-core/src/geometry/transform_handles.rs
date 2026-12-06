//! Where the selection's transform handles are drawn: port of
//! `packages/element/src/transformHandles.ts`.
//!
//! A handle is a square `[x, y, width, height]` in scene coordinates. Its
//! size depends on the pointer type (bigger for touch) and is divided by the
//! zoom, so handles keep their size on screen. [`super::resize_test`] finds
//! the handle under a point.

use super::bounds::get_element_absolute_coords;
use super::math::point_rotate_rads;
use super::type_checks::{
    is_elbow_arrow, is_frame_like_element, is_free_draw_element, is_image_element,
    is_linear_element, ElementsMap,
};
use crate::model::Element;
use crate::transform::{TransformHandleDirection, TransformHandleType};

/// `DEFAULT_TRANSFORM_HANDLE_SPACING` (`packages/common/src/constants.ts`).
pub const DEFAULT_TRANSFORM_HANDLE_SPACING: f64 = 2.0;

/// `SIDE_RESIZING_THRESHOLD` (`packages/common/src/constants.ts`): how close
/// (in screen pixels) to a side of the selection a pointer resizes from it.
pub const SIDE_RESIZING_THRESHOLD: f64 = 2.0 * DEFAULT_TRANSFORM_HANDLE_SPACING;

/// `ROTATION_RESIZE_HANDLE_GAP` (`transformHandles.ts`): the gap, in screen
/// pixels, between the rotation handle and the top of the resize handles.
pub const ROTATION_RESIZE_HANDLE_GAP: f64 = 16.0;

/// `PointerType` (`packages/element/src/types.ts`): `PointerEvent.pointerType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PointerType {
    #[default]
    Mouse,
    Pen,
    Touch,
}

impl PointerType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mouse => "mouse",
            Self::Pen => "pen",
            Self::Touch => "touch",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "mouse" => Self::Mouse,
            "pen" => Self::Pen,
            "touch" => Self::Touch,
            _ => return None,
        })
    }

    /// `transformHandleSizes[pointerType]` (`transformHandles.ts`): the
    /// handle size in screen pixels (mouse 8, pen 16, touch 28).
    pub fn transform_handle_size(self) -> f64 {
        match self {
            Self::Mouse => 8.0,
            Self::Pen => 16.0,
            Self::Touch => 28.0,
        }
    }
}

/// `EditorInterface["formFactor"]` (`packages/common/src/editorInterface.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FormFactor {
    Phone,
    Tablet,
    #[default]
    Desktop,
}

/// The fields of `EditorInterface` (`packages/common/src/editorInterface.ts`)
/// that the handle and hit-test code reads: `formFactor` and
/// `userAgent.isMobileDevice`. The default is a desktop browser.
///
/// DEVIATION: upstream's `desktopUIMode`, `userAgent.platform`,
/// `isTouchScreen`, `canFitSidebar` and `isLandscape` are left out; none of
/// the ported code reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EditorInterface {
    pub form_factor: FormFactor,
    /// `userAgent.isMobileDevice`.
    pub is_mobile_device: bool,
}

/// The fields of the editor's `selectedLinearElement` (a
/// `LinearElementEditor`, `linearElementEditor.ts`) that handles and hit
/// tests read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SelectedLinearElement {
    /// `isEditing`: the line editor is open.
    pub is_editing: bool,
    /// `isDragging`: a point is being dragged.
    pub is_dragging: bool,
    /// `hoverPointIndex`: the hovered point, or `-1`.
    pub hover_point_index: i64,
}

impl Default for SelectedLinearElement {
    fn default() -> Self {
        Self {
            is_editing: false,
            is_dragging: false,
            hover_point_index: -1,
        }
    }
}

/// `TransformHandle` (`transformHandles.ts`): `[x, y, width, height]` in
/// scene coordinates.
pub type TransformHandle = [f64; 4];

/// `TransformHandles` (`transformHandles.ts`): the handles drawn for an
/// element or a selection. `None` for a handle that is not drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransformHandles {
    pub nw: Option<TransformHandle>,
    pub ne: Option<TransformHandle>,
    pub sw: Option<TransformHandle>,
    pub se: Option<TransformHandle>,
    pub rotation: Option<TransformHandle>,
    pub n: Option<TransformHandle>,
    pub s: Option<TransformHandle>,
    pub w: Option<TransformHandle>,
    pub e: Option<TransformHandle>,
}

impl TransformHandles {
    /// The handle of `handle_type`.
    pub fn get(&self, handle_type: TransformHandleType) -> Option<TransformHandle> {
        use TransformHandleDirection as D;
        match handle_type {
            TransformHandleType::Rotation => self.rotation,
            TransformHandleType::Resize(d) => match d {
                D::N => self.n,
                D::S => self.s,
                D::W => self.w,
                D::E => self.e,
                D::Nw => self.nw,
                D::Ne => self.ne,
                D::Sw => self.sw,
                D::Se => self.se,
            },
        }
    }

    /// The handles drawn, in upstream's key order (`Object.keys`): `nw`,
    /// `ne`, `sw`, `se`, `rotation`, `n`, `s`, `w`, `e`. Where handles
    /// overlap, the hit tests take the first.
    pub fn iter(&self) -> impl Iterator<Item = (TransformHandleType, TransformHandle)> + '_ {
        use TransformHandleDirection as D;
        use TransformHandleType::{Resize, Rotation};
        [
            (Resize(D::Nw), self.nw),
            (Resize(D::Ne), self.ne),
            (Resize(D::Sw), self.sw),
            (Resize(D::Se), self.se),
            (Rotation, self.rotation),
            (Resize(D::N), self.n),
            (Resize(D::S), self.s),
            (Resize(D::W), self.w),
            (Resize(D::E), self.e),
        ]
        .into_iter()
        .filter_map(|(t, h)| h.map(|h| (t, h)))
    }

    /// Whether no handle is drawn (upstream's `{}`).
    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }
}

/// The handles to leave out: upstream's `{ [T in TransformHandleType]?:
/// boolean }` (`transformHandles.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct OmitSides {
    pub n: bool,
    pub s: bool,
    pub w: bool,
    pub e: bool,
    pub nw: bool,
    pub ne: bool,
    pub sw: bool,
    pub se: bool,
    pub rotation: bool,
}

impl OmitSides {
    /// `{}`: draw every handle.
    pub const NONE: Self = Self {
        n: false,
        s: false,
        w: false,
        e: false,
        nw: false,
        ne: false,
        sw: false,
        se: false,
        rotation: false,
    };
}

const SIDES: OmitSides = OmitSides {
    n: true,
    s: true,
    w: true,
    e: true,
    ..OmitSides::NONE
};

/// `DEFAULT_OMIT_SIDES` (`transformHandles.ts`): the side handles are not
/// drawn (sides resize by grabbing the selection border instead).
pub const DEFAULT_OMIT_SIDES: OmitSides = SIDES;

/// `OMIT_SIDES_FOR_MULTIPLE_ELEMENTS` (`transformHandles.ts`).
pub const OMIT_SIDES_FOR_MULTIPLE_ELEMENTS: OmitSides = SIDES;

/// `OMIT_SIDES_FOR_FRAME` (`transformHandles.ts`): frames don't rotate.
pub const OMIT_SIDES_FOR_FRAME: OmitSides = OmitSides {
    rotation: true,
    ..SIDES
};

/// `OMIT_SIDES_FOR_LINE_SLASH` (`transformHandles.ts`): a two-point line
/// going up to the right keeps only its `ne` and `sw` corners.
pub const OMIT_SIDES_FOR_LINE_SLASH: OmitSides = OmitSides {
    nw: true,
    se: true,
    ..SIDES
};

/// `OMIT_SIDES_FOR_LINE_BACKSLASH` (`transformHandles.ts`).
pub const OMIT_SIDES_FOR_LINE_BACKSLASH: OmitSides = SIDES;

impl OmitSides {
    fn omits(&self, handle_type: TransformHandleType) -> bool {
        use TransformHandleDirection as D;
        match handle_type {
            TransformHandleType::Rotation => self.rotation,
            TransformHandleType::Resize(d) => match d {
                D::N => self.n,
                D::S => self.s,
                D::W => self.w,
                D::E => self.e,
                D::Nw => self.nw,
                D::Ne => self.ne,
                D::Sw => self.sw,
                D::Se => self.se,
            },
        }
    }
}

/// `generateTransformHandle(x, y, width, height, cx, cy, angle)`
/// (`transformHandles.ts`): the handle at `[x, y, width, height]` before
/// rotation, moved so its center rotates with the element.
fn generate_transform_handle(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    cx: f64,
    cy: f64,
    angle: f64,
) -> TransformHandle {
    let [xx, yy] = point_rotate_rads([x + width / 2.0, y + height / 2.0], [cx, cy], angle);
    [xx - width / 2.0, yy - height / 2.0, width, height]
}

/// `canResizeFromSides(editorInterface)` (`transformHandles.ts`): false
/// on a phone with a mobile user agent.
pub fn can_resize_from_sides(editor_interface: &EditorInterface) -> bool {
    !(editor_interface.form_factor == FormFactor::Phone && editor_interface.is_mobile_device)
}

/// `getOmitSidesForEditorInterface(editorInterface)`
/// (`transformHandles.ts`): [`DEFAULT_OMIT_SIDES`] where the sides can be
/// grabbed, otherwise none (a phone draws side handles instead).
pub fn get_omit_sides_for_editor_interface(editor_interface: &EditorInterface) -> OmitSides {
    if can_resize_from_sides(editor_interface) {
        return DEFAULT_OMIT_SIDES;
    }
    OmitSides::NONE
}

/// `getTransformHandlesFromCoords([x1, y1, x2, y2, cx, cy], angle, zoom,
/// pointerType, omitSides, margin, spacing)` (`transformHandles.ts`).
/// Upstream's defaults are `omit_sides` [`OmitSides::NONE`], `margin` 4 and
/// `spacing` [`DEFAULT_TRANSFORM_HANDLE_SPACING`].
#[allow(clippy::too_many_arguments)]
pub fn get_transform_handles_from_coords(
    [x1, y1, x2, y2, cx, cy]: [f64; 6],
    angle: f64,
    zoom: f64,
    pointer_type: PointerType,
    omit_sides: &OmitSides,
    margin: f64,
    spacing: f64,
) -> TransformHandles {
    use TransformHandleDirection as D;
    use TransformHandleType::{Resize, Rotation};

    let size = pointer_type.transform_handle_size();
    let handle_width = size / zoom;
    let handle_height = size / zoom;

    let handle_margin_x = size / zoom;
    let handle_margin_y = size / zoom;

    let width = x2 - x1;
    let height = y2 - y1;
    let dashed_line_margin = margin / zoom;
    let centering_offset = (size - spacing * 2.0) / (2.0 * zoom);

    let handle = |handle_type: TransformHandleType, x: f64, y: f64| {
        (!omit_sides.omits(handle_type))
            .then(|| generate_transform_handle(x, y, handle_width, handle_height, cx, cy, angle))
    };

    let left = x1 - dashed_line_margin - handle_margin_x + centering_offset;
    let top = y1 - dashed_line_margin - handle_margin_y + centering_offset;
    let right = x2 + dashed_line_margin - centering_offset;
    let bottom = y2 + dashed_line_margin - centering_offset;
    let mut transform_handles = TransformHandles {
        nw: handle(Resize(D::Nw), left, top),
        ne: handle(Resize(D::Ne), right, top),
        sw: handle(Resize(D::Sw), left, bottom),
        se: handle(Resize(D::Se), right, bottom),
        rotation: handle(
            Rotation,
            x1 + width / 2.0 - handle_width / 2.0,
            y1 - dashed_line_margin - handle_margin_y + centering_offset
                - ROTATION_RESIZE_HANDLE_GAP / zoom,
        ),
        ..TransformHandles::default()
    };

    // We only want to show height handles (all cardinal directions) above a
    // certain size. Note: we render using "mouse" size so we should also use
    // "mouse" size for this check
    let minimum_size_for_eight_handles = (5.0 * PointerType::Mouse.transform_handle_size()) / zoom;
    if width.abs() > minimum_size_for_eight_handles {
        let x = x1 + width / 2.0 - handle_width / 2.0;
        transform_handles.n = handle(Resize(D::N), x, top);
        transform_handles.s = handle(Resize(D::S), x, bottom);
    }
    if height.abs() > minimum_size_for_eight_handles {
        let y = y1 + height / 2.0 - handle_height / 2.0;
        transform_handles.w = handle(Resize(D::W), left, y);
        transform_handles.e = handle(Resize(D::E), right, y);
    }

    transform_handles
}

/// `getTransformHandles(element, zoom, elementsMap, pointerType, omitSides)`
/// (`transformHandles.ts`): the handles drawn around a single selected
/// element. Upstream's defaults are [`PointerType::Mouse`] and
/// [`DEFAULT_OMIT_SIDES`]; callers on a device pass
/// [`get_omit_sides_for_editor_interface`].
///
/// None for a locked element or an elbow arrow. A two-point line or
/// freedraw keeps only the two corners its ends are at (and rotation), a
/// frame has no rotation handle.
pub fn get_transform_handles(
    element: &Element,
    zoom: f64,
    elements_map: ElementsMap<'_>,
    pointer_type: PointerType,
    omit_sides: &OmitSides,
) -> TransformHandles {
    // so that when locked element is selected (especially when you toggle lock
    // via keyboard) the locked element is visually distinct, indicating
    // you can't move/resize
    if element.locked || is_elbow_arrow(element) {
        return TransformHandles::default();
    }

    let mut omit_sides = *omit_sides;
    if is_free_draw_element(element) || is_linear_element(element) {
        if let Some(&[_, [p1x, p1y]]) = element.points() {
            // only check the last point because starting point is always (0,0)
            if p1x == 0.0 || p1y == 0.0 {
                omit_sides = OMIT_SIDES_FOR_LINE_BACKSLASH;
            } else if p1x > 0.0 && p1y < 0.0 {
                omit_sides = OMIT_SIDES_FOR_LINE_SLASH;
            } else if p1x > 0.0 && p1y > 0.0 {
                omit_sides = OMIT_SIDES_FOR_LINE_BACKSLASH;
            } else if p1x < 0.0 && p1y > 0.0 {
                omit_sides = OMIT_SIDES_FOR_LINE_SLASH;
            } else if p1x < 0.0 && p1y < 0.0 {
                omit_sides = OMIT_SIDES_FOR_LINE_BACKSLASH;
            }
        }
    } else if is_frame_like_element(element) {
        omit_sides.rotation = true;
    }
    let margin = if is_linear_element(element) {
        DEFAULT_TRANSFORM_HANDLE_SPACING + 8.0
    } else if is_image_element(element) {
        0.0
    } else {
        DEFAULT_TRANSFORM_HANDLE_SPACING
    };
    get_transform_handles_from_coords(
        get_element_absolute_coords(element, elements_map, true),
        element.angle,
        zoom,
        pointer_type,
        &omit_sides,
        margin,
        if is_image_element(element) {
            0.0
        } else {
            DEFAULT_TRANSFORM_HANDLE_SPACING
        },
    )
}

/// `hasBoundingBox(elements, appState, editorInterface)`
/// (`transformHandles.ts`): whether the selection shows its dashed bounding
/// box (and with it, transform handles).
///
/// Not while a line point is edited or dragged; never for a lone elbow
/// arrow; for a lone line or arrow only with three or more points, and not
/// on mobile devices.
pub fn has_bounding_box(
    elements: &[&Element],
    selected_linear_element: Option<&SelectedLinearElement>,
    editor_interface: &EditorInterface,
) -> bool {
    if selected_linear_element.is_some_and(|l| l.is_editing || l.is_dragging) {
        return false;
    }
    if elements.len() > 1 {
        return true;
    }
    let Some(element) = elements.first() else {
        // `elements[0]` is undefined: neither an elbow arrow nor linear
        return true;
    };
    if is_elbow_arrow(element) {
        // Elbow arrows cannot be resized as single selected elements
        return false;
    }
    if !is_linear_element(element) {
        return true;
    }

    // on mobile/tablet we currently don't show bbox because of resize issues
    // (also prob best for simplicity's sake)
    element.points().map_or(0, <[_]>::len) > 2 && !editor_interface.is_mobile_device
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Element;
    use serde_json::json;

    fn element(v: serde_json::Value) -> Element {
        Element::from_json(v).unwrap()
    }

    fn line(points: serde_json::Value) -> Element {
        element(
            json!({"id": "l", "type": "line", "x": 0, "y": 0, "width": 100, "height": 100, "points": points}),
        )
    }

    #[test]
    fn handle_sizes_per_pointer_type() {
        let h = get_transform_handles_from_coords(
            [0.0, 0.0, 100.0, 100.0, 50.0, 50.0],
            0.0,
            1.0,
            PointerType::Touch,
            &OmitSides::NONE,
            4.0,
            DEFAULT_TRANSFORM_HANDLE_SPACING,
        );
        // size 28, margin 4, centeringOffset (28 - 4) / 2 = 12
        assert_eq!(h.nw, Some([-20.0, -20.0, 28.0, 28.0]));
        assert_eq!(h.se, Some([92.0, 92.0, 28.0, 28.0]));
        assert_eq!(h.rotation, Some([36.0, -36.0, 28.0, 28.0]));
        assert_eq!(h.n, Some([36.0, -20.0, 28.0, 28.0]));
        assert_eq!(h.e, Some([92.0, 36.0, 28.0, 28.0]));
    }

    #[test]
    fn small_selection_has_no_side_handles() {
        let h = get_transform_handles_from_coords(
            [0.0, 0.0, 40.0, 41.0, 20.0, 20.5],
            0.0,
            1.0,
            PointerType::Mouse,
            &OmitSides::NONE,
            4.0,
            DEFAULT_TRANSFORM_HANDLE_SPACING,
        );
        assert!(h.n.is_none() && h.s.is_none());
        assert!(h.w.is_some() && h.e.is_some());
    }

    #[test]
    fn two_point_lines_keep_the_corners_of_their_ends() {
        let map_of = |e: &Element| {
            get_transform_handles(
                e,
                1.0,
                ElementsMap::new(std::slice::from_ref(e)),
                PointerType::Mouse,
                &DEFAULT_OMIT_SIDES,
            )
        };
        let slash = line(json!([[0, 0], [100, -100]]));
        let h = map_of(&slash);
        assert!(h.nw.is_none() && h.se.is_none());
        assert!(h.ne.is_some() && h.sw.is_some() && h.rotation.is_some());
        let backslash = line(json!([[0, 0], [100, 100]]));
        let h = map_of(&backslash);
        assert!(h.nw.is_some() && h.se.is_some());
    }

    #[test]
    fn locked_elements_and_frames() {
        let locked = element(
            json!({"id": "r", "type": "rectangle", "width": 100, "height": 100, "locked": true}),
        );
        let h = get_transform_handles(
            &locked,
            1.0,
            ElementsMap::new(std::slice::from_ref(&locked)),
            PointerType::Mouse,
            &DEFAULT_OMIT_SIDES,
        );
        assert!(h.is_empty());
        let frame = element(json!({"id": "f", "type": "frame", "width": 100, "height": 100}));
        let h = get_transform_handles(
            &frame,
            1.0,
            ElementsMap::new(std::slice::from_ref(&frame)),
            PointerType::Mouse,
            &DEFAULT_OMIT_SIDES,
        );
        assert!(h.rotation.is_none() && h.nw.is_some());
    }

    /// `linearElementEditor.test.tsx` "should hide the bounding box while
    /// creating or dragging a point", on the state it asserts on.
    #[test]
    fn has_bounding_box_hidden_while_dragging_a_point() {
        let line = line(json!([[0, 0], [50, 50], [100, 100]]));
        let desktop = EditorInterface::default();
        let dragging = SelectedLinearElement {
            is_dragging: true,
            ..Default::default()
        };
        assert!(!has_bounding_box(&[&line], Some(&dragging), &desktop));
        assert!(has_bounding_box(
            &[&line],
            Some(&SelectedLinearElement::default()),
            &desktop
        ));
        let mobile = EditorInterface {
            is_mobile_device: true,
            ..desktop
        };
        assert!(!has_bounding_box(&[&line], None, &mobile));
        let two = self::line(json!([[0, 0], [100, 100]]));
        assert!(!has_bounding_box(&[&two], None, &desktop));
        assert!(has_bounding_box(&[&two, &line], None, &mobile));
    }

    #[test]
    fn phone_resizes_from_side_handles() {
        let phone = EditorInterface {
            form_factor: FormFactor::Phone,
            is_mobile_device: true,
        };
        assert!(!can_resize_from_sides(&phone));
        assert_eq!(get_omit_sides_for_editor_interface(&phone), OmitSides::NONE);
        let tablet = EditorInterface {
            form_factor: FormFactor::Tablet,
            is_mobile_device: true,
        };
        assert!(can_resize_from_sides(&tablet));
        assert_eq!(
            get_omit_sides_for_editor_interface(&tablet),
            DEFAULT_OMIT_SIDES
        );
    }
}
