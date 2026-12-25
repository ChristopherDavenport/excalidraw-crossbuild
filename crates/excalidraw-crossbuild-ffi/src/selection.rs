//! The selection and the selection tool: what the document has selected,
//! the web editor's tap, drag, box-select and double-tap behaviour as
//! pointer events, and the geometry an app needs to draw the selection
//! (bounds, borders, transform handles).
//!
//! The rules are upstream's (`App.selection.ts`, `App.selectionTool.ts`,
//! `transformHandles.ts`, `renderInteractiveScene`), ported in
//! `excalidraw_crossbuild_core::actions::{app_selection, selection_tool}`,
//! `excalidraw_crossbuild_core::geometry::{transform_handles, resize_test}` and
//! `excalidraw_crossbuild_core::render::selection_overlay`.

use excalidraw_crossbuild_core::actions::app_selection::{self, SelectOptions};
use excalidraw_crossbuild_core::actions::app_text::TextEditingContext;
use excalidraw_crossbuild_core::actions::drawing_tool::DrawingSession;
use excalidraw_crossbuild_core::actions::duplicate::duplicate_dragged_selection;
use excalidraw_crossbuild_core::actions::frame::update_frame_membership_after_drag;
use excalidraw_crossbuild_core::actions::groups::get_selected_group_ids;
use excalidraw_crossbuild_core::actions::line_editor::{
    self, LineEditorPointerDown, LineEditorPointerMove,
};
use excalidraw_crossbuild_core::actions::selection::{
    get_selected_elements, BoxSelectionMode, SelectedElementsOpts,
};
use excalidraw_crossbuild_core::actions::selection_tool::{
    action_select_all, handle_canvas_double_click, CanvasDoubleClick, SelectionModifiers,
    SelectionPointerDown, SelectionPointerMove,
};
use excalidraw_crossbuild_core::geometry::bounds::get_grid_point;
use excalidraw_crossbuild_core::geometry::bounds::{
    get_common_bounds_of, get_element_absolute_coords,
};
use excalidraw_crossbuild_core::geometry::drag_elements::{
    drag_selected_elements_in_scene, get_selected_element_ids, DRAGGING_THRESHOLD,
};
use excalidraw_crossbuild_core::geometry::frame::{
    get_element_at_position, get_elements_at_position, ElementAtPositionOptions, HitTestContext,
};
use excalidraw_crossbuild_core::geometry::resize_test::{
    get_transform_handle_at, TransformHandleAtState,
};
use excalidraw_crossbuild_core::geometry::snapping::{
    get_reference_snap_points, get_visible_gaps, is_snapping_enabled, snap_dragged_elements,
    SnapCache, SnapLine, SnapLineDirection, SnappingState,
};
use excalidraw_crossbuild_core::geometry::transform_handles::{
    EditorInterface, FormFactor as CoreFormFactor, PointerType, SelectedLinearElement,
};
use excalidraw_crossbuild_core::geometry::type_checks::{is_image_element, ElementsMap};
use excalidraw_crossbuild_core::history::CaptureUpdateAction;
use excalidraw_crossbuild_core::model::{Element, ElementData};
use excalidraw_crossbuild_core::render::selection_overlay::{
    get_focus_point_handles, get_selection_overlay, SelectionBorderKind as CoreBorderKind,
    SelectionOverlayConfig,
};
use excalidraw_crossbuild_core::scene::trigger_update;
use excalidraw_crossbuild_core::transform::resize::get_resize_offset_xy;
use excalidraw_crossbuild_core::transform::{
    transform_elements, TransformHandleType, TransformOptions,
};
use serde_json::Value;

use crate::drawing::{self, drawing_pointer, PointerUp, Tool};
use crate::lasso::{self, ScenePoint};
use crate::line_editor::{apply_line_outcome, refresh_hover};
use crate::{
    failed, frame_rendering, Capture, EditGuard, ExcalidrawDocument, ExcalidrawError, Gesture,
    Inner,
};

/// The kind of device, which decides the transform handles: phones resize
/// from side handles, tablets and desktops from the sides' borders.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum FormFactor {
    #[default]
    Phone,
    Tablet,
    Desktop,
}

impl From<FormFactor> for EditorInterface {
    fn from(f: FormFactor) -> Self {
        let (form_factor, is_mobile_device) = match f {
            FormFactor::Phone => (CoreFormFactor::Phone, true),
            FormFactor::Tablet => (CoreFormFactor::Tablet, true),
            FormFactor::Desktop => (CoreFormFactor::Desktop, false),
        };
        EditorInterface {
            form_factor,
            is_mobile_device,
        }
    }
}

/// What a pointer event comes from; handles are bigger to touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PointerKind {
    Touch,
    Pen,
    Mouse,
}

impl From<PointerKind> for PointerType {
    fn from(p: PointerKind) -> Self {
        match p {
            PointerKind::Touch => PointerType::Touch,
            PointerKind::Pen => PointerType::Pen,
            PointerKind::Mouse => PointerType::Mouse,
        }
    }
}

/// Modifier keys held during a pointer event. On the web: Shift adds to the
/// selection (and keeps aspect ratio / snaps angles while transforming),
/// Ctrl/Cmd selects inside groups, Alt selects the element below (and
/// resizes from the center).
#[derive(Debug, Clone, Copy, Default, uniffi::Record)]
pub struct PointerModifiers {
    pub shift: bool,
    pub ctrl_or_cmd: bool,
    pub alt: bool,
}

impl From<PointerModifiers> for SelectionModifiers {
    fn from(m: PointerModifiers) -> Self {
        SelectionModifiers {
            shift: m.shift,
            ctrl_or_cmd: m.ctrl_or_cmd,
            alt: m.alt,
        }
    }
}

/// What a pointer gesture is doing.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PointerAction {
    /// Nothing beyond (possibly) changing the selection.
    None,
    /// Resizing or rotating the selection with a transform handle
    /// (`"nw"`, `"e"`, …, `"rotation"`).
    Transform { handle: String },
    /// Moving the selection.
    Drag,
    /// Moving the line editor's points, or an elbow arrow's segment (see
    /// [`ExcalidrawDocument::line_editor`]).
    EditPoints,
    /// Selecting with a rubber band; see
    /// [`ExcalidrawDocument::selection_box`].
    BoxSelect,
    /// Drawing with the active tool: the element being drawn (`None` once
    /// a click finished a line).
    Draw { element_id: Option<String> },
    /// Selecting with a lasso; see [`ExcalidrawDocument::lasso_path`].
    Lasso,
}

/// The selection.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Selection {
    /// The selected elements (not deleted), in z-order.
    pub element_ids: Vec<String>,
    /// The selected groups.
    pub group_ids: Vec<String>,
    /// The group being edited (entered by double tap), if any.
    pub editing_group_id: Option<String>,
}

/// An axis-aligned rectangle in scene coordinates.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct Bounds {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

/// An element's unrotated box `(x1, y1)-(x2, y2)` (bound text included),
/// rotated by `angle` radians about `(cx, cy)` (`getElementAbsoluteCoords`).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ElementBounds {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub cx: f64,
    pub cy: f64,
    pub angle: f64,
}

/// What a selection border outlines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SelectionBorderKind {
    Element,
    /// A selected group, or the group being edited.
    Group,
}

/// A selection border as the web editor draws it: the rectangle
/// `(x1, y1)-(x2, y2)` grown by `padding`, rotated by `angle` about
/// `(cx, cy)`, stroked `1 / zoom` wide, dashed `[8 / zoom, 4 / zoom]` when
/// `dashed`, in `#ced4da` when `locked` and the selection color otherwise.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SelectionBorder {
    pub kind: SelectionBorderKind,
    /// The element or group outlined.
    pub id: String,
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub cx: f64,
    pub cy: f64,
    pub angle: f64,
    pub padding: f64,
    pub dashed: bool,
    pub locked: bool,
}

/// The dashed box around a multi-selection: `(x1, y1)-(x2, y2)` grown by
/// `padding`, stroked `1 / zoom` wide with a `[2 / zoom]` dash.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct MultiSelectionBox {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub padding: f64,
}

/// A transform handle `[x, y, width, height]` before rotation; the web
/// editor rotates it by [`SelectionOverlay::handles_angle`] about its
/// center and draws `"rotation"` as a circle, the others as rounded
/// squares, filled white and stroked in the selection color.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TransformHandleRect {
    pub handle: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// What the web editor draws over the scene for the selection, in scene
/// coordinates.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SelectionOverlay {
    /// In paint order.
    pub borders: Vec<SelectionBorder>,
    pub multi_selection_box: Option<MultiSelectionBox>,
    pub handles: Vec<TransformHandleRect>,
    pub handles_angle: f64,
    /// The focus point handles of the selected bound arrow's ends, start
    /// first.
    pub focus_points: Vec<FocusPointHandle>,
}

/// A focus point handle of a bound arrow's end (upstream's
/// `renderFocusPointIndicator`), in scene coordinates. The web editor
/// draws a line from the arrow's end (`arrow_x`, `arrow_y`) to the focus
/// point (`x`, `y`), `1 / zoom` wide and dashed `[4 / zoom, 4 / zoom]`,
/// then a circle of `radius` (already divided by the zoom) at the focus
/// point stroked `1 / zoom` wide, both in `rgba(134, 131, 226, 0.6)`; the
/// circle is filled `rgba(134, 131, 226, 0.9)` when `hovered`,
/// `rgba(255, 255, 255, 0.9)` otherwise. When `highlighted` (hovered, not
/// dragged) a disc of radius `POINT_HANDLE_SIZE / zoom` in
/// `rgba(105, 101, 219, 0.4)` goes under it. Dragging the handle (a
/// `pointer_down` on it) moves where the arrow's end aims.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FocusPointHandle {
    pub x: f64,
    pub y: f64,
    pub arrow_x: f64,
    pub arrow_y: f64,
    pub hovered: bool,
    pub highlighted: bool,
    pub radius: f64,
}

/// A gesture of the selection tool, from `pointer_down` to `pointer_up`.
#[derive(Clone)]
pub(crate) enum PointerGesture {
    /// Resizing or rotating; the pointer-down state is [`Inner::gesture`].
    Transform {
        handle: TransformHandleType,
        origin: [f64; 2],
        /// `pointerDownState.resize.offset`: from the pointer to the
        /// handle's edge.
        offset: [f64; 2],
        /// The transform started (an Alt-press waits for a real drag).
        started: bool,
    },
    /// Selecting, then possibly dragging or box-selecting.
    Select {
        down: Box<SelectionPointerDown>,
        /// `pointerDownState.originalElements`.
        originals: Vec<Element>,
    },
}

/// The object snapping of a selection drag (`App.selectionTool`'s
/// `snapDraggedElements` drive): upstream's static `SnapCache`,
/// `appState.snapLines` and `appState.selectedElementsAreBeingDragged`.
#[derive(Debug, Default)]
pub(crate) struct DragSnap {
    cache: SnapCache,
    lines: Vec<SnapLine>,
    being_dragged: bool,
}

/// The kind of a [`SnapLineRecord`] (`SnapLine["type"]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SnapLineKind {
    /// `PointSnapLine`: points on one vertical or horizontal line.
    Points,
    /// `GapSnapLine`: one gap between elements, equal to another.
    Gap,
    /// `PointerSnapLine`.
    Pointer,
}

/// The direction of a gap or pointer snap line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SnapDirection {
    Horizontal,
    Vertical,
}

/// One of `appState.snapLines`, to draw over the scene in scene
/// coordinates while a drag snaps (see
/// [`ExcalidrawDocument::snap_lines`]).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SnapLineRecord {
    pub kind: SnapLineKind,
    /// `Points`: every snapped point, in order along the line; `Gap` and
    /// `Pointer`: the line's two ends.
    pub points: Vec<ScenePoint>,
    /// `None` for `Points`.
    pub direction: Option<SnapDirection>,
}

impl From<&SnapLine> for SnapLineRecord {
    fn from(line: &SnapLine) -> Self {
        let point = |p: &[f64; 2]| ScenePoint { x: p[0], y: p[1] };
        let dir = |d: &SnapLineDirection| match d {
            SnapLineDirection::Horizontal => SnapDirection::Horizontal,
            SnapLineDirection::Vertical => SnapDirection::Vertical,
        };
        match line {
            SnapLine::Points { points } => SnapLineRecord {
                kind: SnapLineKind::Points,
                points: points.iter().map(point).collect(),
                direction: None,
            },
            SnapLine::Gap { direction, points } => SnapLineRecord {
                kind: SnapLineKind::Gap,
                points: points.iter().map(point).collect(),
                direction: Some(dir(direction)),
            },
            SnapLine::Pointer { direction, points } => SnapLineRecord {
                kind: SnapLineKind::Pointer,
                points: points.iter().map(point).collect(),
                direction: Some(dir(direction)),
            },
        }
    }
}

impl Inner {
    /// The hit-test state of the editor (`appState`'s zoom, selection and
    /// frame clipping).
    pub(crate) fn hit_test_context(&self) -> HitTestContext {
        let frames = frame_rendering(&self.scene.app_state);
        HitTestContext {
            zoom: self.zoom,
            selected_element_ids: self.selection.selected_element_ids.clone(),
            frame_clip: frames.enabled && frames.clip,
            is_mobile_device: self.editor_interface.is_mobile_device,
        }
    }

    /// `appState.boxSelectionMode` (`"contain"` by default).
    pub(crate) fn box_selection_mode(&self) -> BoxSelectionMode {
        match self
            .scene
            .app_state
            .get("boxSelectionMode")
            .and_then(Value::as_str)
        {
            Some("overlap") => BoxSelectionMode::Overlap,
            _ => BoxSelectionMode::Contain,
        }
    }

    pub(crate) fn selection_record(&self) -> Selection {
        Selection {
            element_ids: self.selected_ids(),
            group_ids: get_selected_group_ids(&self.selection),
            editing_group_id: self.selection.editing_group_id().map(str::to_owned),
        }
    }

    /// The selection's transform handle under the point, if any
    /// (`AppSelectionTool.getTransformHandleAt`).
    pub(crate) fn transform_handle_at(
        &self,
        x: f64,
        y: f64,
        pointer: PointerKind,
    ) -> Option<TransformHandleType> {
        let elements = &self.scene.elements;
        let selected: Vec<&Element> = get_selected_elements(
            elements,
            &self.selection.selected_element_ids,
            SelectedElementsOpts::default(),
        )
        .into_iter()
        .map(|i| &elements[i])
        .collect();
        let state = TransformHandleAtState {
            selected_element_ids: &self.selection.selected_element_ids,
            zoom: self.zoom,
            element_link_selector_open: false,
            selected_linear_element: self.selection.selected_linear_element.as_ref().map(|l| {
                SelectedLinearElement {
                    is_editing: l.is_editing,
                    is_dragging: l.is_dragging,
                    hover_point_index: l.hover_point_index as i64,
                }
            }),
            editing_text_element_id: None,
            cropping_element_id: self.crop.element_id.as_deref(),
        };
        get_transform_handle_at(
            &selected,
            elements,
            x,
            y,
            pointer.into(),
            &self.editor_interface,
            &state,
        )
        .map(|(_, handle)| handle)
    }

    /// `maybeHandleResize` on a pointer move: the pointer, less the
    /// handle's offset, snaps to the grid unless Ctrl/Cmd is held (no
    /// object snapping).
    fn move_transform(
        &mut self,
        x: f64,
        y: f64,
        modifiers: PointerModifiers,
        measurer: &crate::Measurer,
    ) -> Result<(), ExcalidrawError> {
        let Some(PointerGesture::Transform {
            handle,
            origin,
            offset,
            started,
        }) = &mut self.pointer
        else {
            return Ok(());
        };
        let handle = *handle;
        // an alt-resize resizes only once it's a deliberate drag, leaving
        // alt-clicks to cycle the selection
        if modifiers.alt
            && handle != TransformHandleType::Rotation
            && !*started
            && (x - origin[0]).hypot(y - origin[1]) * self.zoom < DRAGGING_THRESHOLD
        {
            return Ok(());
        }
        *started = true;
        let [ox, oy] = *offset;
        let grid_size = if modifiers.ctrl_or_cmd {
            None
        } else {
            self.effective_grid_size()
        };
        let [resize_x, resize_y] = get_grid_point(x - ox, y - oy, grid_size);
        // in the crop editor, the handles crop the image
        if crate::crop::maybe_handle_crop(self, handle, [resize_x, resize_y], modifiers, measurer) {
            return Ok(());
        }
        let g = self
            .gesture
            .as_ref()
            .ok_or_else(|| failed("no transform in progress"))?;
        let map = ElementsMap::non_deleted(&self.scene.elements);
        let selected: Vec<&Element> = g.ids.iter().filter_map(|id| map.get(id)).collect();
        // images are proportional by default, and so is a sticky note's
        // corner; Shift frees them
        let proportional_by_default = selected.iter().any(|e| is_image_element(e))
            || (selected.len() == 1
                && matches!(selected[0].data, ElementData::StickyNote { .. })
                && matches!(handle, TransformHandleType::Resize(d) if d.as_str().len() == 2));
        let opts = TransformOptions {
            should_rotate_with_discrete_angle: modifiers.shift,
            should_resize_from_center: modifiers.alt,
            should_maintain_aspect_ratio: proportional_by_default != modifiers.shift,
        };
        transform_elements(
            &mut self.scene.elements,
            &g.originals,
            handle,
            &g.ids,
            opts,
            [resize_x, resize_y],
            g.center,
            measurer,
            self.env.as_mut(),
        );
        Ok(())
    }
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// Set the view's zoom (`appState.zoom.value`, 1 = 100%): hit
    /// tolerances and transform handles are sized in screen pixels.
    pub fn set_zoom(&self, zoom: f64) {
        if zoom.is_finite() && zoom > 0.0 {
            self.lock().zoom = zoom;
        }
    }

    /// Set the kind of device (phone by default).
    pub fn set_form_factor(&self, form_factor: FormFactor) {
        let mut inner = self.lock();
        inner.editor_interface = form_factor.into();
        inner.is_touch_screen = form_factor != FormFactor::Desktop;
    }

    /// The selection.
    pub fn selection(&self) -> Selection {
        self.lock().selection_record()
    }

    /// Select the elements alone, with their groups (`deep`: the elements
    /// themselves, editing their innermost group if they share one, as
    /// Ctrl+click does). Locked, deleted and unknown ids are skipped. The
    /// change becomes part of the next undo step.
    #[uniffi::method(default(deep = false))]
    pub fn select(&self, ids: Vec<String>, deep: bool) -> Selection {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let Inner {
            scene, selection, ..
        } = &mut *guard;
        app_selection::select(
            &scene.elements,
            selection,
            &ids,
            SelectOptions {
                deep,
                include_locked: false,
            },
        );
        guard.selection_record()
    }

    /// Add the elements (with their groups) to the selection. A frame and
    /// its children are never selected together.
    pub fn add_to_selection(&self, ids: Vec<String>) -> Selection {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let Inner {
            scene, selection, ..
        } = &mut *guard;
        app_selection::add(&scene.elements, selection, &ids, false);
        guard.selection_record()
    }

    /// Remove the elements, with the group they're selected through, from
    /// the selection.
    pub fn remove_from_selection(&self, ids: Vec<String>) -> Selection {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let Inner {
            scene, selection, ..
        } = &mut *guard;
        app_selection::remove(&scene.elements, selection, &ids);
        guard.selection_record()
    }

    /// Clear the selection and leave the edited group.
    pub fn clear_selection(&self) {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        app_selection::clear(&mut guard.selection);
    }

    /// Select everything that isn't locked (Cmd+A), as an undo step.
    pub fn select_all(&self) -> Selection {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        guard.selection = action_select_all(&guard.scene.elements);
        guard.selection_record()
    }

    /// The element a tap at scene point (x, y) hits: the topmost hit, unless
    /// that is hit only within its bounding box while another element's
    /// shape is hit (`getElementAtPosition`). Locked elements and labels
    /// are not hit.
    pub fn element_at(&self, x: f64, y: f64) -> Option<String> {
        let inner = self.lock();
        let ctx = inner.hit_test_context();
        get_element_at_position(
            &inner.scene.elements,
            x,
            y,
            ElementAtPositionOptions::default(),
            &ctx,
        )
        .map(|i| inner.scene.elements[i].id.clone())
    }

    /// Every element hit at scene point (x, y), bottom to top
    /// (`getElementsAtPosition`), locked ones and labels included if asked.
    #[uniffi::method(default(include_locked = false, include_bound_text = false))]
    pub fn elements_at(
        &self,
        x: f64,
        y: f64,
        include_locked: bool,
        include_bound_text: bool,
    ) -> Vec<String> {
        let inner = self.lock();
        let ctx = inner.hit_test_context();
        get_elements_at_position(
            &inner.scene.elements,
            x,
            y,
            include_bound_text,
            include_locked,
            &ctx,
        )
        .into_iter()
        .map(|i| inner.scene.elements[i].id.clone())
        .collect()
    }

    /// An element's box (with its label) and rotation.
    pub fn element_bounds(&self, id: String) -> Option<ElementBounds> {
        let inner = self.lock();
        let map = ElementsMap::non_deleted(&inner.scene.elements);
        let element = map.get(&id)?;
        let [x1, y1, x2, y2, cx, cy] = get_element_absolute_coords(element, map, true);
        Some(ElementBounds {
            x1,
            y1,
            x2,
            y2,
            cx,
            cy,
            angle: element.angle,
        })
    }

    /// The axis-aligned bounds of the selected elements (rotation
    /// included), or `None` when nothing is selected.
    pub fn selection_bounds(&self) -> Option<Bounds> {
        let inner = self.lock();
        let ids = inner.selected_ids();
        if ids.is_empty() {
            return None;
        }
        let map = ElementsMap::non_deleted(&inner.scene.elements);
        let [x1, y1, x2, y2] = get_common_bounds_of(ids.iter().filter_map(|id| map.get(id)), map);
        Some(Bounds { x1, y1, x2, y2 })
    }

    /// The selection's borders and transform handles, as the web editor
    /// draws them. Handles are sized for `pointer`: the web editor draws
    /// them for a mouse but a touch grabs a larger area (see
    /// [`Self::transform_handle_at`]).
    #[uniffi::method(default(pointer = None))]
    pub fn selection_overlay(&self, pointer: Option<PointerKind>) -> SelectionOverlay {
        let inner = self.lock();
        let is_rotating = matches!(
            inner.pointer,
            Some(PointerGesture::Transform {
                handle: TransformHandleType::Rotation,
                ..
            })
        );
        let config = SelectionOverlayConfig {
            zoom: inner.zoom,
            editor_interface: inner.editor_interface,
            pointer_type: pointer.unwrap_or(PointerKind::Mouse).into(),
            view_mode: false,
            is_rotating,
        };
        let overlay = get_selection_overlay(
            &inner.scene.elements,
            &inner.selection,
            &config,
            false,
            false,
        );
        SelectionOverlay {
            borders: overlay
                .borders
                .into_iter()
                .map(|b| SelectionBorder {
                    kind: match b.kind {
                        CoreBorderKind::Element => SelectionBorderKind::Element,
                        CoreBorderKind::Group => SelectionBorderKind::Group,
                    },
                    id: b.id,
                    x1: b.x1,
                    y1: b.y1,
                    x2: b.x2,
                    y2: b.y2,
                    cx: b.cx,
                    cy: b.cy,
                    angle: b.angle,
                    padding: b.padding,
                    dashed: b.dashed,
                    locked: b.locked,
                })
                .collect(),
            multi_selection_box: overlay.multi_selection_box.map(|m| MultiSelectionBox {
                x1: m.x1,
                y1: m.y1,
                x2: m.x2,
                y2: m.y2,
                padding: m.padding,
            }),
            handles: overlay
                .handles
                .into_iter()
                .map(|(t, [x, y, width, height])| TransformHandleRect {
                    handle: t.as_str().to_owned(),
                    x,
                    y,
                    width,
                    height,
                })
                .collect(),
            handles_angle: overlay.handles_angle,
            focus_points: get_focus_point_handles(
                &inner.scene.elements,
                &inner.selection,
                inner.zoom,
                inner.binding_preference,
            )
            .into_iter()
            .map(|h| FocusPointHandle {
                x: h.x,
                y: h.y,
                arrow_x: h.arrow_x,
                arrow_y: h.arrow_y,
                hovered: h.hovered,
                highlighted: h.highlighted,
                radius: h.radius,
            })
            .collect(),
        }
    }

    /// The selection's transform handle at scene point (x, y) for a pointer
    /// of the given kind (`"nw"`, …, `"rotation"`), if any.
    pub fn transform_handle_at(&self, x: f64, y: f64, pointer: PointerKind) -> Option<String> {
        self.lock()
            .transform_handle_at(x, y, pointer)
            .map(|h| h.as_str().to_owned())
    }

    /// A pointer went down at scene point (x, y), with `pressure` (0 to 1;
    /// 0.5, what browsers report for a mouse, means "simulate it").
    ///
    /// With the selection tool: on a transform handle, a resize/rotate
    /// starts; otherwise the selection changes as on the web (tap selects,
    /// Shift adds, Ctrl/Cmd selects inside groups, Alt picks the element
    /// below). With a drawing tool (see [`Self::set_active_tool`]), the
    /// selection is cleared and a new element starts. Follow with
    /// [`Self::pointer_move`] and [`Self::pointer_up`].
    ///
    /// A pointer down while another pointer is down (a second finger)
    /// ends the drawing in progress as its pointer up would, and draws
    /// nothing; a short freedraw stroke is discarded.
    #[uniffi::method(default(pressure = 0.5))]
    pub fn pointer_down(
        &self,
        x: f64,
        y: f64,
        pointer: PointerKind,
        modifiers: PointerModifiers,
        pressure: f64,
    ) -> PointerAction {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        if matches!(pointer, PointerKind::Touch | PointerKind::Pen) {
            guard.is_touch_screen = true;
        }
        let first_pen = drawing::is_first_pen(&guard, pointer);
        let action = match guard.active_tool.drawing() {
            Some(tool) => {
                guard.gesture = None;
                guard.pointer = None;
                drawing::pointer_down(&mut guard, tool, x, y, pointer, modifiers, pressure)
            }
            None => {
                guard.lasso = None;
                let lasso = if guard.active_tool == Tool::Lasso {
                    lasso::lasso_tool_pointer_down(&mut guard, x, y, pointer, modifiers)
                } else if guard.transform_handle_at(x, y, pointer).is_none() {
                    lasso::selection_tool_pointer_down(&mut guard, x, y, modifiers)
                } else {
                    None
                };
                match lasso {
                    Some(action) => action,
                    None => selection_pointer_down(&mut guard, x, y, pointer, modifiers),
                }
            }
        };
        if first_pen {
            drawing::pen_detected(&mut guard);
        }
        action
    }
}

/// The selection tool's pointer down.
fn selection_pointer_down(
    guard: &mut EditGuard<'_>,
    x: f64,
    y: f64,
    pointer: PointerKind,
    modifiers: PointerModifiers,
) -> PointerAction {
    {
        guard.gesture = None;
        guard.pointer = None;
        if let Some(handle) = guard.transform_handle_at(x, y, pointer) {
            let ids = guard.selected_ids();
            let offset = get_resize_offset_xy(Some(handle), &guard.scene.elements, &ids, x, y);
            guard.gesture = Some(Gesture::new(&guard.scene.elements, &ids));
            guard.pointer = Some(PointerGesture::Transform {
                handle,
                origin: [x, y],
                offset,
                started: false,
            });
            return PointerAction::Transform {
                handle: handle.as_str().to_owned(),
            };
        }
        let (down, outcome) = guard.with_line_editor(|elements, selection, _, ctx, env| {
            line_editor::selection_pointer_down(
                elements,
                selection,
                [x, y],
                modifiers.into(),
                ctx,
                env,
            )
        });
        apply_line_outcome(guard, &outcome);
        let down = match down {
            // an Alt-click in the editor added a point: that ends the
            // gesture
            LineEditorPointerDown::AddedPoint => return PointerAction::EditPoints,
            LineEditorPointerDown::Gesture(down) => down,
        };
        // a pointer down on anything but the image being cropped leaves the
        // crop editor (`AppSelectionTool.handleSelectionOnPointerDown`)
        if guard.crop.element_id.is_some()
            && down.hit_element.as_ref().map(|e| &e.id) != guard.crop.element_id.as_ref()
        {
            crate::crop::finish_image_cropping(guard);
        }
        guard.crop.last_offset = [0.0, 0.0];
        let originals = guard
            .scene
            .elements
            .iter()
            .filter(|e| !e.is_deleted)
            .cloned()
            .collect();
        guard.pointer = Some(PointerGesture::Select { down, originals });
        PointerAction::None
    }
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// The pointer moved to scene point (x, y), with `pressure` (see
    /// [`Self::pointer_down`]): resizes or rotates, drags the selection, or
    /// updates the box selection; with a drawing tool, the new element
    /// follows the pointer. With no pointer down, while a line is placed
    /// point by point ([`Self::is_placing_points`]), the next point
    /// follows the pointer (a mouse or pen hovering).
    ///
    /// An Alt-drag of the selection duplicates it on its first move and
    /// drags the copies, leaving the originals in place; releasing Alt
    /// later keeps the copies (as upstream).
    ///
    /// With the grid on (`appState.gridModeEnabled`), drags and resizes
    /// snap to it unless Ctrl/Cmd is held; Shift locks a drag to one axis.
    /// With object snapping on (`appState.objectsSnapModeEnabled`, see
    /// [`Self::set_objects_snap_mode_enabled`]) a dragged selection snaps
    /// to other elements' corners, centers and gaps; Ctrl/Cmd turns it off
    /// for the move (or on, with object snapping and the grid off). The
    /// snap lines to draw are [`Self::snap_lines`].
    ///
    /// DEVIATION: resizes, new elements and linear-element points don't
    /// snap to other elements.
    #[uniffi::method(default(pressure = 0.5))]
    pub fn pointer_move(
        &self,
        x: f64,
        y: f64,
        modifiers: PointerModifiers,
        pressure: f64,
    ) -> Result<PointerAction, ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        if guard.drawing.is_some() {
            return Ok(drawing::pointer_move(&mut guard, x, y, modifiers, pressure));
        }
        if guard.lasso.is_some() {
            return Ok(lasso::pointer_move(&mut guard, x, y, modifiers));
        }
        // a transform or a drag measures (bound text follows); hovering
        // doesn't
        if guard.pointer.is_some() {
            guard.measure(&self.measurer);
        }
        match &guard.pointer {
            None => {
                // a mouse or pen hovering: the line editor's hovered point
                let event = drawing_pointer(x, y, PointerKind::Mouse, modifiers, pressure);
                let outcome = guard.line_editor_hover(&event);
                apply_line_outcome(&mut guard, &outcome);
                return Ok(PointerAction::None);
            }
            Some(PointerGesture::Transform { handle, .. }) => {
                let handle = handle.as_str().to_owned();
                guard.move_transform(x, y, modifiers, &self.measurer)?;
                guard.check_measure()?;
                return Ok(PointerAction::Transform { handle });
            }
            Some(PointerGesture::Select { .. }) => {}
        }
        guard.last_move = Some([x, y]);
        let mode = guard.box_selection_mode();
        let event = drawing_pointer(x, y, PointerKind::Mouse, modifiers, pressure);
        let Some(PointerGesture::Select {
            mut down,
            originals,
        }) = guard.pointer.take()
        else {
            unreachable!("checked above");
        };
        let (moved, outcome) =
            guard.with_line_editor(|elements, selection, suggested, ctx, env| {
                line_editor::selection_pointer_move(
                    elements, selection, suggested, &mut down, &event, mode, ctx, env,
                )
            });
        apply_line_outcome(&mut guard, &outcome);
        guard.pointer = Some(PointerGesture::Select { down, originals });
        let action = match moved {
            LineEditorPointerMove::Editor => return Ok(PointerAction::EditPoints),
            LineEditorPointerMove::Selection(action) => action,
        };
        // Ctrl/Cmd skips the grid (`event[KEYS.CTRL_OR_CMD] ? null :
        // getEffectiveGridSize()`)
        let grid_size = if modifiers.ctrl_or_cmd {
            None
        } else {
            guard.effective_grid_size()
        };
        if action == SelectionPointerMove::DragSelection && guard.crop.element_id.is_some() {
            let Some(PointerGesture::Select { down, .. }) = &guard.pointer else {
                unreachable!("set above");
            };
            let hit = down.hit_element.as_ref().map(|e| e.id.clone());
            let [ox, oy] = down.origin;
            let mut drag_offset = [x - ox, y - oy];
            if modifiers.shift {
                let (distance_x, distance_y) = (drag_offset[0].abs(), drag_offset[1].abs());
                if distance_x < distance_y {
                    drag_offset[0] = 0.0;
                }
                if distance_x > distance_y {
                    drag_offset[1] = 0.0;
                }
            }
            if crate::crop::maybe_move_crop_region(&mut guard, hit.as_deref(), drag_offset) {
                if let Some(PointerGesture::Select { down, .. }) = &mut guard.pointer {
                    down.drag_has_occurred = true;
                }
                return Ok(PointerAction::Drag);
            }
        }
        let grid_mode_enabled = guard.effective_grid_size().is_some();
        let objects_snap_mode_enabled = guard.objects_snap_mode_enabled_inner();
        let Inner {
            scene,
            env,
            selection,
            pointer,
            snap,
            zoom,
            active_tool,
            ..
        } = &mut *guard;
        let Some(PointerGesture::Select { down, originals }) = pointer else {
            unreachable!("set above");
        };
        let action = match action {
            SelectionPointerMove::DragSelection => {
                let selected_ids: Vec<String> =
                    selection.selected_element_ids.iter().cloned().collect();
                let refs: Vec<&str> = selected_ids.iter().map(String::as_str).collect();
                let ids = get_selected_element_ids(&scene.elements, &refs);
                let [ox, oy] = down.origin;
                let mut drag_offset = [x - ox, y - oy];
                // We only drag in one direction if shift is pressed
                // (`handleSelectionDragOnPointerMove`)
                if modifiers.shift {
                    let (distance_x, distance_y) = (drag_offset[0].abs(), drag_offset[1].abs());
                    if distance_x < distance_y {
                        drag_offset[0] = 0.0;
                    }
                    if distance_x > distance_y {
                        drag_offset[1] = 0.0;
                    }
                }
                let snap_offset = {
                    let map = ElementsMap::non_deleted(&scene.elements);
                    let selected: Vec<&Element> = ids.iter().filter_map(|id| map.get(id)).collect();
                    let enabled = is_snapping_enabled(
                        &SnappingState {
                            objects_snap_mode_enabled,
                            grid_mode_enabled,
                            active_tool_is_lasso: *active_tool == Tool::Lasso,
                            selected_elements_are_being_dragged: snap.being_dragged,
                        },
                        Some(modifiers.ctrl_or_cmd),
                        &selected,
                    );
                    // Snap cache *must* be synchronously populated before
                    // initial drag (`maybeCacheVisibleGaps`,
                    // `maybeCacheReferenceSnapPoints`).
                    // DEVIATION: the editor doesn't know the host's scroll,
                    // so the whole scene is the viewport: elements off
                    // screen are snap references too.
                    let viewport = [
                        f64::NEG_INFINITY,
                        f64::NEG_INFINITY,
                        f64::INFINITY,
                        f64::INFINITY,
                    ];
                    if enabled && snap.cache.visible_gaps.is_none() {
                        snap.cache.visible_gaps =
                            Some(get_visible_gaps(&scene.elements, &selected, viewport, map));
                    }
                    if enabled && snap.cache.reference_snap_points.is_none() {
                        snap.cache.reference_snap_points = Some(get_reference_snap_points(
                            &scene.elements,
                            &selected,
                            viewport,
                            map,
                        ));
                    }
                    // `snapDraggedElements(originalElements, ...)`: the
                    // selection at its pointer-down position
                    let original_map = ElementsMap::new(originals);
                    let original_selected: Vec<&Element> =
                        ids.iter().filter_map(|id| original_map.get(id)).collect();
                    let result = snap_dragged_elements(
                        &original_selected,
                        &mut drag_offset,
                        &snap.cache,
                        enabled,
                        *zoom,
                        map,
                    );
                    snap.lines = result.snap_lines;
                    result.snap_offset
                };
                // the editor's scene: each moved element updates it
                drag_selected_elements_in_scene(
                    &mut scene.elements,
                    originals,
                    &ids,
                    drag_offset,
                    snap_offset,
                    grid_size,
                    true,
                    &self.measurer,
                    env.as_mut(),
                );
                // We duplicate the selected element if alt is pressed on
                // pointer move (`AppSelectionTool
                // .handleSelectionDragOnPointerMove`)
                if modifiers.alt && !down.has_been_duplicated {
                    duplicate_dragged_selection(
                        &mut scene.elements,
                        selection,
                        down,
                        originals,
                        [x, y],
                        &self.measurer,
                        env.as_mut(),
                    )
                    .map_err(failed)?;
                }
                snap.being_dragged = true;
                PointerAction::Drag
            }
            SelectionPointerMove::BoxSelection => PointerAction::BoxSelect,
            SelectionPointerMove::None => PointerAction::None,
        };
        // Alt during a box selection switches to a lasso from there
        // (`onPointerMoveFromPointerDownHandler`)
        if action == PointerAction::BoxSelect && modifiers.alt {
            let [ox, oy] = down.origin;
            if !modifiers.shift {
                selection.editing_group_id = None;
            }
            guard.start_lasso(ox, oy, modifiers.shift, true);
            guard.active_tool = Tool::Lasso;
            return Ok(PointerAction::Lasso);
        }
        guard.check_measure()?;
        Ok(action)
    }

    /// The rubber band of the current box selection, if one is being drawn.
    pub fn selection_box(&self) -> Option<Bounds> {
        match &self.lock().pointer {
            Some(PointerGesture::Select { down, .. }) => {
                down.selection_box().map(|[x1, y1, x2, y2]| Bounds {
                    x1: x1.min(x2),
                    y1: y1.min(y2),
                    x2: x1.max(x2),
                    y2: y1.max(y2),
                })
            }
            _ => None,
        }
    }

    /// The snap lines of the selection drag in progress
    /// (`appState.snapLines`), in scene coordinates; empty when nothing
    /// snaps and after the pointer goes up.
    ///
    /// Upstream draws them (`renderSnaps` in `renderer/renderSnaps.ts`)
    /// over the scene in `#ff6b6b` (light theme) or `#ff9090` (dark), with
    /// a line width of `1 / zoom`:
    /// - `Points`: a line from the first point to the last, and a cross
    ///   at each point (both diagonals, `2 / zoom` from the point).
    /// - `Gap`: with `full = 8 / zoom`, a tick of `±full` across the line
    ///   at each end, the line between them, and in the middle two short
    ///   ticks of `±full / 2` across it, `full / 4` either side of the
    ///   midpoint (an "equal gap" mark). `Horizontal` gaps run along x,
    ///   their ticks along y; `Vertical` the other way.
    /// - `Pointer`: a cross at the first point and a line to the second.
    pub fn snap_lines(&self) -> Vec<SnapLineRecord> {
        self.lock()
            .snap
            .lines
            .iter()
            .map(SnapLineRecord::from)
            .collect()
    }

    /// The pointer went up at scene point (x, y): ends a transform, drops
    /// dragged elements into (or out of) frames, and settles the selection
    /// (e.g. a tap on a selected element of a multi-selection selects it
    /// alone, a tap on empty canvas clears it). The gesture becomes an undo
    /// step when the web editor makes it one.
    ///
    /// With a drawing tool, the drawing ends: the new element is selected
    /// and the tool returns to the selection tool, unless locked (see
    /// [`PointerUp`]). A tap or short drag with the line or arrow tool
    /// draws a fixed-length line on a touch screen and starts placing
    /// points with a mouse. Browsers report a pressure of 0 on pointer up,
    /// which a freedraw stroke's last point records.
    pub fn pointer_up(
        &self,
        x: f64,
        y: f64,
        modifiers: PointerModifiers,
    ) -> Result<PointerUp, ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        if guard.lasso.is_some() {
            return Ok(lasso::pointer_up(&mut guard, true));
        }
        if drawing::is_drawing(&guard) {
            return Ok(drawing::pointer_up(&mut guard, x, y, modifiers, true));
        }
        let selection = selection_pointer_up(&mut guard, x, y, modifiers)?;
        Ok(PointerUp {
            selection,
            active_tool: guard.active_tool_record(),
            edit_text_in_container: None,
        })
    }

    /// The system took the pointer over (a scroll, a pinch, palm
    /// rejection): the gesture ends where it is, as a pointer up there
    /// would end it, except that the tool stays as it is.
    pub fn pointer_cancel(&self, x: f64, y: f64) -> Result<Selection, ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let none = PointerModifiers::default();
        if guard.lasso.is_some() {
            return Ok(lasso::pointer_up(&mut guard, false).selection);
        }
        if guard.drawing.as_ref().is_some_and(|d| d.is_pointer_down()) {
            return Ok(drawing::pointer_up(&mut guard, x, y, none, false).selection);
        }
        selection_pointer_up(&mut guard, x, y, none)
    }
}

/// The selection tool's pointer up.
fn selection_pointer_up(
    guard: &mut EditGuard<'_>,
    x: f64,
    y: f64,
    modifiers: PointerModifiers,
) -> Result<Selection, ExcalidrawError> {
    {
        // `snapLines: []`, `SnapCache.destroy()`,
        // `selectedElementsAreBeingDragged: false`
        guard.snap = DragSnap::default();
        let pointer = guard.pointer.take();
        // click outside the cropping region to exit (`App
        // .handleCanvasPointerUp`), then `isCropping: false`
        if guard.crop.element_id.is_some() {
            let resizing = matches!(pointer, Some(PointerGesture::Transform { .. }));
            let hit = match &pointer {
                Some(PointerGesture::Select { down, .. }) => {
                    down.hit_element.as_ref().map(|e| e.id.clone())
                }
                _ => None,
            };
            let leaves = match &hit {
                None => !guard.crop.is_cropping && !resizing,
                Some(id) => Some(id) != guard.crop.element_id.as_ref(),
            };
            if leaves {
                crate::crop::finish_image_cropping(guard);
            }
        }
        guard.crop.is_cropping = false;
        match pointer {
            None => {}
            Some(PointerGesture::Transform { .. }) => {
                guard.capture = Some(Capture::Now(CaptureUpdateAction::Immediately));
                guard.end_transform()?;
            }
            Some(PointerGesture::Select { down, .. }) => {
                let ctx = guard.hit_test_context();
                let Inner {
                    scene,
                    env,
                    selection,
                    ..
                } = &mut **guard;
                if down.drag_has_occurred {
                    let dropped = update_frame_membership_after_drag(
                        &mut scene.elements,
                        selection,
                        [x, y],
                        &ctx,
                        env.as_mut(),
                    )
                    .map_err(failed)?;
                    // `scene.replaceAllElements` ends with `triggerUpdate`
                    trigger_update(env.as_mut());
                    if dropped.exited_editing_group {
                        selection.editing_group_id = None;
                    }
                }
                let event = drawing_pointer(x, y, PointerKind::Mouse, modifiers, 0.0);
                let (up, outcome) =
                    guard.with_line_editor(|elements, selection, suggested, ctx, env| {
                        line_editor::selection_pointer_up(
                            elements, selection, suggested, &down, &event, ctx, env,
                        )
                    });
                if up.capture {
                    guard.capture = Some(Capture::Now(CaptureUpdateAction::Immediately));
                }
                apply_line_outcome(guard, &outcome);
                if outcome.refresh_hover {
                    refresh_hover(guard, x, y, modifiers);
                }
            }
        }
        Ok(guard.selection_record())
    }
}

/// What the text editor opens on after a double tap
/// ([`DoubleTapOutcome::edit_text`]). Exactly one of three:
///
/// - `text_id`: edit this existing text (a free text, or a label);
/// - `container_id` (no `text_id`): type a new label into this container
///   (a shape, sticky note or arrow);
/// - neither: type a new free text at (`x`, `y`).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TextEditTarget {
    /// The existing text to edit.
    pub text_id: Option<String>,
    /// Without `text_id`: the container the new text is the label of.
    pub container_id: Option<String>,
    /// Without `text_id` or `container_id`: the scene point the new text's
    /// `x` and `y` are (as for `create_element`, before the text's
    /// alignment offsets them; upstream's `newTextElement` position): the
    /// tap, moved up by half a line of the current font so that the first
    /// line centers on it, or with the grid on, the grid point above and
    /// left of the tap; when the tap snaps to a container's center, that
    /// center. For a label, the container's center; for an existing text,
    /// the tap.
    pub x: f64,
    pub y: f64,
}

/// What a double tap did, and what the app does next. At most one is set;
/// none when the double tap did nothing, or only something the document
/// shows (the line editor opened, an elbow arrow's segment released).
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct DoubleTapOutcome {
    /// The group entered (`Selection::editing_group_id`).
    pub entered_group: Option<String>,
    /// The app opens its text editor on this.
    pub edit_text: Option<TextEditTarget>,
    /// An iframe or embeddable the app activates (lets the user interact
    /// with its content; upstream's `activeEmbeddable`).
    pub embeddable: Option<String>,
    /// The image the crop editor opened on (see
    /// [`ExcalidrawDocument::cropping_element_id`]).
    pub cropping: Option<String>,
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// A double tap at scene point (x, y), after its two taps' pointer
    /// events, as upstream's `handleCanvasDoubleClick` with the selection
    /// tool (with any other tool, or while a line is placed point by
    /// point, it does nothing). In order:
    ///
    /// - With Alt: nothing.
    /// - On a lone selected line (an arrow with Ctrl/Cmd): opens its line
    ///   editor (see [`Self::line_editor`]); on a fixed segment of a
    ///   selected elbow arrow, releases it.
    /// - A lone selected image: in its crop editor, on a handle, uncrops
    ///   that side (a corner's two; with Alt, the opposite side(s) too);
    ///   else opens the crop editor on it (`cropping`). Alt does nothing
    ///   before this, so the mirrored uncrop is unreachable, as upstream.
    /// - On an element of a selected group: enters that group (later taps
    ///   select inside it); `entered_group`.
    /// - On an iframe or embeddable: `embeddable`, for the app to activate.
    /// - Else, unless the line editor is editing, text (`edit_text`): a
    ///   single selected text, the label of a single selected container or
    ///   of the container tapped (whose center the tap snaps to when it is
    ///   filled, labelled or its outline is tapped; Ctrl/Cmd skips
    ///   containers), else the text tapped, else a new label when the tap
    ///   is near the container's center, else a new free text there.
    ///
    /// Don't call it while the app's text editor is open (upstream ignores
    /// double clicks then).
    pub fn double_tap(&self, x: f64, y: f64, modifiers: PointerModifiers) -> DoubleTapOutcome {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        // the pointer moves there first
        let event = drawing_pointer(x, y, PointerKind::Mouse, modifiers, 0.5);
        let hovered = guard.line_editor_hover(&event);
        apply_line_outcome(&mut guard, &hovered);
        // alt-clicks cycle the selection, so their double-click does nothing
        if modifiers.alt {
            return DoubleTapOutcome::default();
        }
        // case: double-clicking with arrow/line tool selected would both
        // create text and enter multiElement mode
        let placing_points = guard
            .drawing
            .as_ref()
            .is_some_and(DrawingSession::is_placing_points);
        // double click only creates/edits text in selection mode
        if placing_points || guard.active_tool != Tool::Selection {
            return DoubleTapOutcome::default();
        }
        let outcome = guard.with_line_editor(|elements, selection, _, ctx, env| {
            line_editor::double_click(elements, selection, &event, ctx, env)
        });
        apply_line_outcome(&mut guard, &outcome);
        if outcome.handled {
            return DoubleTapOutcome::default();
        }
        // `maybeUncropSides`, else `startImageCropping`
        let lone_image = match guard.selected_ids().as_slice() {
            [one] => guard
                .scene
                .elements
                .iter()
                .find(|e| &e.id == one && !e.is_deleted && is_image_element(e))
                .map(|e| e.id.clone()),
            _ => None,
        };
        if let Some(id) = lone_image {
            if crate::crop::maybe_uncrop_sides(&mut guard, &id, x, y, modifiers.alt, &self.measurer)
            {
                return DoubleTapOutcome::default();
            }
            crate::crop::start_image_cropping(&mut guard, id.clone());
            return DoubleTapOutcome {
                cropping: Some(id),
                ..Default::default()
            };
        }
        let hit_test = guard.hit_test_context();
        let grid_size = guard.effective_grid_size();
        let Inner {
            scene,
            selection,
            item_style,
            ..
        } = &mut *guard;
        let ctx = TextEditingContext {
            grid_size,
            font_size: item_style.font_size,
            font_family: &item_style.font_family,
            hit_test: &hit_test,
        };
        let elements = &scene.elements;
        let id_of = |i: usize| elements[i].id.clone();
        let outcome =
            match handle_canvas_double_click(elements, selection, [x, y], modifiers.into(), &ctx) {
                CanvasDoubleClick::None => DoubleTapOutcome::default(),
                CanvasDoubleClick::EnteredGroup(group) => DoubleTapOutcome {
                    entered_group: Some(group),
                    ..Default::default()
                },
                CanvasDoubleClick::Embeddable(id) => DoubleTapOutcome {
                    embeddable: Some(id),
                    ..Default::default()
                },
                CanvasDoubleClick::EditText(target) => DoubleTapOutcome {
                    edit_text: Some(TextEditTarget {
                        text_id: target.text.map(id_of),
                        container_id: target.container.map(id_of),
                        x: target.x,
                        y: target.y,
                    }),
                    ..Default::default()
                },
            };
        if outcome.entered_group.is_some() {
            guard.capture = Some(Capture::Now(CaptureUpdateAction::Immediately));
        }
        outcome
    }
}
