//! Drawing with the editor's tools: a shape, frame or sticky note dragged
//! out, a freedraw stroke, and lines and arrows (dragged, tapped, or placed
//! point by point with a mouse), as pure functions over the elements, the
//! selection and a [`DrawingSession`].
//!
//! Port of the drawing-tool parts of `App.tsx`: `handleCanvasPointerDown`
//! (the second-finger freedraw branch, `clearSelectionIfNotUsingSelection`
//! and the tool dispatch), `handleFreeDrawElementOnPointerDown`,
//! `handleLinearElementOnPointerDown`, `createGenericElementOnPointerDown`,
//! `createFrameElementOnPointerDown`, the new-element branches of
//! `onPointerMoveFromPointerDownHandler` and `maybeDragNewGenericElement`,
//! the multi-point branch of `handleCanvasPointerMove`, and
//! `onPointerUpFromPointerDownHandler`; of `dragNewElement`
//! (`element/src/dragElements.ts`), `getPerfectElementSize`,
//! `getLockedLinearCursorAlignSize`, `getNormalizedDimensions` and
//! `isInvisiblySmallElement` (`element/src/sizeHelpers.ts`),
//! `LinearElementEditor.handlePointDragging`, `handlePointerMove`,
//! `handlePointerUp` and `_getShiftLockedDelta`
//! (`element/src/linearElementEditor.ts`), `toggleLinePolygonState`
//! (`element/src/shape.ts`), and of `actionFinalize`
//! (`excalidraw/actions/actionFinalize.tsx`).
//!
//! # Call order
//!
//! The caller keeps an `Option<DrawingSession>` (upstream's `newElement` and
//! `multiElement`, with the parts of `selectedLinearElement` and
//! `pointerDownState` drawing reads) and passes it to every call:
//!
//! 1. [`drawing_pointer_down`] with the active tool starts an element (or,
//!    while placing points with a mouse, adds a point or finishes).
//! 2. [`drawing_pointer_move`] while the pointer is down drags the new
//!    element; [`drawing_hover`] while it's up moves the next point of a
//!    line being placed point by point.
//! 3. [`drawing_pointer_up`] completes the gesture.
//! 4. [`action_finalize`] (Enter or Escape, or the "done" button) finishes
//!    a line being placed point by point.
//!
//! Each returns a [`DrawingOutcome`]: how the change is captured for undo,
//! whether the tool reverts to the selection tool, and what the app should
//! do next.
//!
//! # What the host does around the calls
//!
//! As the editor does after each update, the host commits the store with
//! the outcome's capture, then drops deleted elements from the selection
//! ([`app_selection::drop_deleted`], `componentDidUpdate`). Before
//! [`drawing_hover`] it asks [`drawing_hover_adds_point`]: upstream commits
//! (`IMMEDIATELY`) before that point is added. An element removed with
//! [`DrawingOutcome::update_scene_never`] goes to the store as a micro
//! action. A click is a pointer down and a pointer up, with a commit after
//! each.
//!
//! Upstream draws a random `sceneNonce` on each scene update
//! ([`trigger_update`]); the functions here make those draws where upstream
//! does, so that in test mode seeds and version nonces come out as the web
//! app's.
//!
//! Arrows bind to the shapes their ends are on as they are drawn: the start
//! on pointer down, the end as it is dragged or placed
//! ([`point_dragging_updates`]), and on finishing
//! ([`bind_or_unbind_binding_element`]). Binding follows
//! [`DrawingContext::binding_enabled`], flipped while Ctrl is held; the
//! element an end would bind to is [`DrawingSession::suggested_binding`].
//!
//! DEVIATION: only upstream's default binding strategy is ported, not the
//! `COMPLEX_BINDINGS` feature flag's (bind modes switched by hovering,
//! `handleDelayedBindModeChange` and `handleSkipBindMode`).
//!
//! DEVIATION: object snapping (`snapNewElement`, snap lines) is not
//! ported; grid snapping is.
//!
//! DEVIATION: the text, image, embeddable, eraser, laser, lasso and
//! autoshape tools are not drawing tools here. A sticky note ends with
//! [`DrawingOutcome::edit_text_in_container`]: upstream starts editing its
//! label (`startTextEditing`), which the app does with its own editor.

use serde_json::{Map, Value};

use super::app_selection;
use super::frame::{add_elements_to_frame, remove_arrows_without_end_in_frame};
use super::insert::insert_new_element;
use super::line_editor::{
    alt_focus_point, bound_element_id, determine_custom_linear_angle, drag_points,
    dragged_point_delta, handle_point_dragging, handle_pointer_up, scene_mutate, PointDragContext,
};
use super::new_element::{
    new_arrow_element, new_element, new_frame_element, new_free_draw_element, new_line_element,
    new_magic_frame_element, new_sticky_note_element, ArrowOpts, ElementOpts, GenericElementType,
    DEFAULT_BACKGROUND_COLOR, DEFAULT_OPACITY, DEFAULT_ROUGHNESS, DEFAULT_STICKY_NOTE_BG,
    DEFAULT_STROKE_COLOR, DEFAULT_STROKE_STREAMLINE,
};
use super::selection_tool::SelectionModifiers;
use super::ElementsState;
use crate::env::Env;
use crate::geometry::binding::{
    get_binding_strategy_for_dragging_binding_element_endpoints, unbind_binding_element_in_scene,
    BindingInitialState, BindingState, BindingStrategy, BindingStrategyOpts, StartOrEnd,
};
use crate::geometry::bounds::get_grid_point;
use crate::geometry::collision::{
    get_elbow_drag_enclosing_ids, get_hovered_element_for_binding, is_point_in_element,
};
use crate::geometry::drag_elements::DRAGGING_THRESHOLD;
use crate::geometry::frame::{
    get_elements_in_new_frame, get_top_layer_frame_at_scene_coords, HitTestContext,
    TopLayerFrameOptions,
};
use crate::geometry::linear_element_editor::{
    create_point_at, get_point_at_index_global_coordinates, LinearElementEditor, PointUpdate,
    PointsPositionUpdates, SuggestedBinding,
};
use crate::geometry::math::{point_distance, points_equal, points_equal_default, Point};
use crate::geometry::transform_handles::PointerType;
use crate::geometry::type_checks::{
    is_arrow_element, is_elbow_arrow, is_frame_like_element, is_free_draw_element, is_line_element,
    is_linear_element, ElementsMap,
};
use crate::geometry::utils::{get_snap_outline_mid_point, is_path_a_loop};
use crate::history::CaptureUpdateAction;
use crate::model::{
    roundness_type, Arrowhead, BindMode, Element, ElementData, FillStyle, FontFamily, Roundness,
    StrokeOptions, StrokeStyle, StrokeVariability,
};
use crate::mutate::{mutate_element, scene_mutate_element};
use crate::rough::jsmath;
use crate::scene::trigger_update;
use crate::text::font::{DEFAULT_FONT_FAMILY, DEFAULT_FONT_SIZE};
use crate::text::sticky_note::{get_sticky_note_min_size, DEFAULT_STICKY_NOTE_SIZE};
use crate::transform::bind_or_unbind_binding_element;
use crate::transform::properties::{get_stroke_width_by_key, ArrowType, Edges, StrokeWidthKey};

/// `MINIMUM_ARROW_SIZE` (`common/src/constants.ts`), in screen pixels.
pub const MINIMUM_ARROW_SIZE: f64 = 20.0;
/// `LINE_CONFIRM_THRESHOLD` (`common/src/constants.ts`): how close to the
/// last placed point a click finishes a line.
pub const LINE_CONFIRM_THRESHOLD: f64 = 8.0;
/// `INVISIBLY_SMALL_ELEMENT_SIZE` (`element/src/sizeHelpers.ts`).
pub const INVISIBLY_SMALL_ELEMENT_SIZE: f64 = 0.1;
/// `SHIFT_LOCKING_ANGLE` (`common/src/constants.ts`).
pub const SHIFT_LOCKING_ANGLE: f64 = std::f64::consts::PI / 12.0;
/// `DEFAULT_STROKE_STREAMLINE_PRECISE` (`common/src/constants.ts`): the
/// smoothing of a stroke drawn with a pen or a finger.
pub const DEFAULT_STROKE_STREAMLINE_PRECISE: f64 = 0.2;
/// `FRAME_STYLE` (`common/src/constants.ts`): stroke color.
const FRAME_STROKE_COLOR: &str = "#bbb";
/// `FRAME_STYLE.strokeWidth`.
const FRAME_STROKE_WIDTH: f64 = 2.0;
/// `LINE_POLYGON_POINT_MERGE_DISTANCE` (`common/src/constants.ts`).
const LINE_POLYGON_POINT_MERGE_DISTANCE: f64 = 20.0;

/// The tools that draw an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawingTool {
    Rectangle,
    Diamond,
    Ellipse,
    StickyNote,
    Frame,
    MagicFrame,
    Freedraw,
    Line,
    Arrow,
}

impl DrawingTool {
    /// The tool's `activeTool.type`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rectangle => "rectangle",
            Self::Diamond => "diamond",
            Self::Ellipse => "ellipse",
            Self::StickyNote => "stickynote",
            Self::Frame => "frame",
            Self::MagicFrame => "magicframe",
            Self::Freedraw => "freedraw",
            Self::Line => "line",
            Self::Arrow => "arrow",
        }
    }

    /// The tool with this `activeTool.type`, if it draws.
    pub fn parse(tool: &str) -> Option<Self> {
        Some(match tool {
            "rectangle" => Self::Rectangle,
            "diamond" => Self::Diamond,
            "ellipse" => Self::Ellipse,
            "stickynote" => Self::StickyNote,
            "frame" => Self::Frame,
            "magicframe" => Self::MagicFrame,
            "freedraw" => Self::Freedraw,
            "line" => Self::Line,
            "arrow" => Self::Arrow,
            _ => return None,
        })
    }

    fn is_linear(self) -> bool {
        matches!(self, Self::Line | Self::Arrow)
    }
}

/// The style new elements get: the `currentItem*` keys of upstream's
/// `AppState`, which the property panel changes when nothing is selected.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemStyle {
    pub stroke_color: String,
    pub background_color: String,
    pub fill_style: FillStyle,
    pub stroke_width: StrokeWidthKey,
    pub stroke_style: StrokeStyle,
    pub roughness: f64,
    pub opacity: f64,
    pub roundness: Edges,
    pub arrow_type: ArrowType,
    pub start_arrowhead: Option<Arrowhead>,
    pub end_arrowhead: Option<Arrowhead>,
    pub stroke_variability: StrokeVariability,
    pub stickynote_stroke_color: String,
    pub stickynote_background_color: String,
    pub font_size: f64,
    pub font_family: FontFamily,
}

impl Default for ItemStyle {
    /// `getDefaultAppState()`'s `currentItem*` values in production.
    /// Upstream's test mode draws with sharp edges
    /// (`currentItemRoundness: isTestEnv() ? "sharp" : "round"`).
    fn default() -> Self {
        Self {
            stroke_color: DEFAULT_STROKE_COLOR.into(),
            background_color: DEFAULT_BACKGROUND_COLOR.into(),
            fill_style: FillStyle::Solid,
            stroke_width: StrokeWidthKey::Medium,
            stroke_style: StrokeStyle::Solid,
            roughness: DEFAULT_ROUGHNESS,
            opacity: DEFAULT_OPACITY,
            roundness: Edges::Round,
            arrow_type: ArrowType::Round,
            start_arrowhead: None,
            end_arrowhead: Some(Arrowhead::Arrow),
            stroke_variability: StrokeVariability::Constant,
            stickynote_stroke_color: DEFAULT_STROKE_COLOR.into(),
            stickynote_background_color: DEFAULT_STICKY_NOTE_BG.into(),
            font_size: DEFAULT_FONT_SIZE,
            font_family: FontFamily::Id(DEFAULT_FONT_FAMILY),
        }
    }
}

impl ItemStyle {
    /// Set the style from upstream's `AppState` keys
    /// (`{"currentItemStrokeColor": "#e03131", "currentItemRoundness":
    /// "sharp", ...}`). Unknown keys are ignored; a known key with a value
    /// of the wrong type is an error, and nothing is changed.
    pub fn apply_json(&mut self, json: &Map<String, Value>) -> Result<(), String> {
        let mut next = self.clone();
        for (key, value) in json {
            let s = || {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{key}: expected a string"))
            };
            let n = || {
                value
                    .as_f64()
                    .ok_or_else(|| format!("{key}: expected a number"))
            };
            let arrowhead = || match value {
                Value::Null => Ok(None),
                Value::String(a) => Ok(Some(Arrowhead::parse(a))),
                _ => Err(format!("{key}: expected an arrowhead or null")),
            };
            match key.as_str() {
                "currentItemStrokeColor" => next.stroke_color = s()?,
                "currentItemBackgroundColor" => next.background_color = s()?,
                "currentItemFillStyle" => next.fill_style = FillStyle::parse(&s()?),
                "currentItemStrokeWidthKey" => {
                    next.stroke_width = match s()?.as_str() {
                        "thin" => StrokeWidthKey::Thin,
                        "medium" => StrokeWidthKey::Medium,
                        "bold" => StrokeWidthKey::Bold,
                        other => return Err(format!("{key}: unknown width {other}")),
                    }
                }
                "currentItemStrokeStyle" => next.stroke_style = StrokeStyle::parse(&s()?),
                "currentItemRoughness" => next.roughness = n()?,
                "currentItemOpacity" => next.opacity = n()?,
                "currentItemRoundness" => {
                    next.roundness = if s()? == "round" {
                        Edges::Round
                    } else {
                        Edges::Sharp
                    }
                }
                "currentItemArrowType" => {
                    next.arrow_type = match s()?.as_str() {
                        "sharp" => ArrowType::Sharp,
                        "round" => ArrowType::Round,
                        "elbow" => ArrowType::Elbow,
                        other => return Err(format!("{key}: unknown arrow type {other}")),
                    }
                }
                "currentItemStartArrowhead" => next.start_arrowhead = arrowhead()?,
                "currentItemEndArrowhead" => next.end_arrowhead = arrowhead()?,
                "currentItemStrokeVariability" => {
                    next.stroke_variability = StrokeVariability::parse(&s()?)
                }
                "currentItemStickynoteStrokeColor" => next.stickynote_stroke_color = s()?,
                "currentItemStickynoteBackgroundColor" => next.stickynote_background_color = s()?,
                "currentItemFontSize" => next.font_size = n()?,
                "currentItemFontFamily" => {
                    next.font_family = match value {
                        Value::Number(_) => FontFamily::Id(
                            value
                                .as_i64()
                                .ok_or_else(|| format!("{key}: expected a font id"))?,
                        ),
                        Value::String(name) => FontFamily::Name(name.clone()),
                        _ => return Err(format!("{key}: expected a font")),
                    }
                }
                _ => {}
            }
        }
        *self = next;
        Ok(())
    }

    /// The style as upstream's `AppState` keys.
    pub fn to_json(&self) -> Map<String, Value> {
        let arrowhead = |a: &Option<Arrowhead>| {
            a.as_ref()
                .map_or(Value::Null, |a| Value::String(a.as_str().into()))
        };
        let mut m = Map::new();
        let mut put = |k: &str, v: Value| {
            m.insert(k.into(), v);
        };
        put("currentItemStrokeColor", self.stroke_color.clone().into());
        put(
            "currentItemBackgroundColor",
            self.background_color.clone().into(),
        );
        put("currentItemFillStyle", self.fill_style.as_str().into());
        put(
            "currentItemStrokeWidthKey",
            match self.stroke_width {
                StrokeWidthKey::Thin => "thin",
                StrokeWidthKey::Medium => "medium",
                StrokeWidthKey::Bold => "bold",
            }
            .into(),
        );
        put("currentItemStrokeStyle", self.stroke_style.as_str().into());
        put("currentItemRoughness", crate::json::number(self.roughness));
        put("currentItemOpacity", crate::json::number(self.opacity));
        put(
            "currentItemRoundness",
            match self.roundness {
                Edges::Round => "round",
                Edges::Sharp => "sharp",
            }
            .into(),
        );
        put(
            "currentItemArrowType",
            match self.arrow_type {
                ArrowType::Sharp => "sharp",
                ArrowType::Round => "round",
                ArrowType::Elbow => "elbow",
            }
            .into(),
        );
        put(
            "currentItemStartArrowhead",
            arrowhead(&self.start_arrowhead),
        );
        put("currentItemEndArrowhead", arrowhead(&self.end_arrowhead));
        put(
            "currentItemStrokeVariability",
            self.stroke_variability.as_str().into(),
        );
        put(
            "currentItemStickynoteStrokeColor",
            self.stickynote_stroke_color.clone().into(),
        );
        put(
            "currentItemStickynoteBackgroundColor",
            self.stickynote_background_color.clone().into(),
        );
        put("currentItemFontSize", crate::json::number(self.font_size));
        put(
            "currentItemFontFamily",
            match &self.font_family {
                FontFamily::Id(id) => Value::from(*id),
                FontFamily::Name(name) => Value::String(name.clone()),
            },
        );
        m
    }

    /// `App.getCurrentItemStrokeWidth(elementType)`.
    fn stroke_width_for(&self, element_type: &str) -> f64 {
        get_stroke_width_by_key(element_type, self.stroke_width)
    }

    /// `App.getCurrentItemRoundness(elementType)`.
    fn roundness_for(&self, element_type: &str) -> Option<Roundness> {
        (self.roundness == Edges::Round).then_some(Roundness {
            kind: if matches!(
                element_type,
                "rectangle" | "embeddable" | "iframe" | "image"
            ) {
                roundness_type::ADAPTIVE_RADIUS
            } else {
                roundness_type::PROPORTIONAL_RADIUS
            },
            value: None,
        })
    }
}

/// The editor state drawing reads.
#[derive(Clone, Debug)]
pub struct DrawingContext<'a> {
    pub style: &'a ItemStyle,
    /// `app.getEffectiveGridSize()`: the grid size if grid mode is on.
    pub grid_size: Option<f64>,
    /// `appState.zoom.value`.
    pub zoom: f64,
    /// `activeTool.locked`: the tool stays after drawing, and the new
    /// element isn't selected.
    pub tool_locked: bool,
    /// `editorInterface.isTouchScreen`: a tap with the line or arrow tool
    /// draws a fixed-length line (a mouse click starts placing points).
    pub is_touch_screen: bool,
    /// `appState.width`, the canvas width in CSS pixels.
    pub viewport_width: f64,
    /// `appState.penMode`: touch doesn't draw (palm rejection while drawing
    /// with a pen).
    pub pen_mode: bool,
    /// For the frame under the pointer.
    pub hit_test: &'a HitTestContext,
    /// `appState.bindingPreference`: arrows bind to shapes. Holding Ctrl
    /// (`DrawingPointer::modifiers.ctrl_or_cmd`) flips it for that event
    /// (`appState.isBindingEnabled`).
    pub binding_enabled: bool,
    /// `appState.isMidpointSnappingEnabled`: an arrow end near the middle
    /// of a shape's side snaps to it.
    pub is_midpoint_snapping_enabled: bool,
}

impl DrawingContext<'_> {
    /// What dragging the points of the element drawn reads.
    pub(crate) fn drag(&self) -> PointDragContext {
        PointDragContext {
            grid_size: self.grid_size,
            zoom: self.zoom,
            binding_enabled: self.binding_enabled,
            is_midpoint_snapping_enabled: self.is_midpoint_snapping_enabled,
            // the element is being drawn (`newElement`)
            new_arrow: true,
        }
    }

    /// `appState.isBindingEnabled` for an event: the preference, flipped
    /// while Ctrl is held.
    fn is_binding_enabled(&self, pointer: Option<&DrawingPointer>) -> bool {
        self.binding_enabled != pointer.is_some_and(|p| p.modifiers.ctrl_or_cmd)
    }

    /// The `appState` the binding strategies read.
    fn binding_state<'b>(
        &self,
        pointer: Option<&DrawingPointer>,
        initial_state: Option<&'b BindingInitialState>,
    ) -> BindingState<'b> {
        BindingState {
            is_binding_enabled: self.is_binding_enabled(pointer),
            is_midpoint_snapping_enabled: self.is_midpoint_snapping_enabled,
            grid_mode_enabled: self.grid_size.is_some(),
            grid_size: self.grid_size.unwrap_or(0.0),
            zoom: self.zoom,
            initial_state,
        }
    }
}

/// A pointer event at scene coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawingPointer {
    pub x: f64,
    pub y: f64,
    pub pointer_type: PointerType,
    /// `event.pressure`: browsers report 0.5 for a mouse with a button down,
    /// which upstream takes to mean "simulate the pressure".
    pub pressure: f64,
    pub modifiers: SelectionModifiers,
}

impl DrawingPointer {
    /// A mouse event at (x, y) with no modifier and the mouse pressure.
    pub fn mouse(x: f64, y: f64) -> Self {
        Self {
            x,
            y,
            pointer_type: PointerType::Mouse,
            pressure: 0.5,
            modifiers: SelectionModifiers::default(),
        }
    }

    fn grid(&self, ctx: &DrawingContext<'_>) -> Option<f64> {
        if self.modifiers.ctrl_or_cmd {
            None
        } else {
            ctx.grid_size
        }
    }
}

/// The state of a pointer gesture (upstream's `PointerDownState`), from
/// pointer down to pointer up.
#[derive(Clone, Debug, PartialEq)]
struct PointerDown {
    origin: Point,
    origin_in_grid: Point,
    last_coords: Point,
    drag_has_occurred: bool,
}

/// An element being drawn: upstream's `newElement` (and `multiElement` while
/// a line is placed point by point), with the pointer gesture and line
/// state drawing it needs.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingSession {
    tool: DrawingTool,
    element_id: Option<String>,
    /// `appState.multiElement`: placing a line's points one click at a time.
    multi: bool,
    pointer: Option<PointerDown>,
    /// `appState.selectedLinearElement` while a line or arrow is drawn.
    linear: Option<LinearElementEditor>,
    /// `appState.lastPointerDownWith`.
    last_pointer_down_with: PointerType,
    /// `appState.suggestedBinding`.
    suggested_binding: Option<SuggestedBinding>,
}

impl DrawingSession {
    /// The tool drawing.
    pub fn tool(&self) -> DrawingTool {
        self.tool
    }

    /// The element being drawn (`newElement`), if any.
    pub fn element_id(&self) -> Option<&str> {
        self.element_id.as_deref()
    }

    /// Whether a line or arrow is being placed point by point
    /// (`multiElement`): later clicks add points, and [`action_finalize`]
    /// finishes it.
    pub fn is_placing_points(&self) -> bool {
        self.multi && self.element_id.is_some()
    }

    /// Whether a pointer is down.
    pub fn is_pointer_down(&self) -> bool {
        self.pointer.is_some()
    }

    /// The element the end of the arrow being drawn would bind to
    /// (`appState.suggestedBinding`), for the app to highlight.
    pub fn suggested_binding(&self) -> Option<&SuggestedBinding> {
        self.suggested_binding.as_ref()
    }

    /// The line editor of the line or arrow being drawn
    /// (`appState.selectedLinearElement` while it is drawn).
    pub fn linear_editor(&self) -> Option<&LinearElementEditor> {
        self.linear.as_ref().filter(|_| self.element_id.is_some())
    }
}

/// What a drawing call did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawingOutcome {
    /// How the change is to be captured for undo: `Some(Immediately)` when
    /// upstream schedules a capture (or an action captures), `Some(Never)`
    /// when upstream updates the scene without recording it, `None` for an
    /// ordinary update (captured with the next undo step).
    pub capture: Option<CaptureUpdateAction>,
    /// The tool reverts to the selection tool (`activeTool` becomes
    /// `preferredSelectionTool`).
    pub revert_tool: bool,
    /// Whether upstream called `store.scheduleCapture()` (as opposed to an
    /// action capturing its result, e.g. `actionFinalize`).
    pub scheduled_capture: bool,
    /// The line editor's element (`selectedLinearElement`): `None` leaves
    /// it as it was, `Some(None)` clears it, `Some(Some(id))` sets it.
    pub selected_linear_element: Option<Option<String>>,
    /// A sticky note was drawn: the app starts editing its label.
    pub edit_text_in_container: Option<String>,
    /// The scene was also updated with `captureUpdate: NEVER`
    /// (`App.updateScene`, a store micro action, applied before the
    /// capture above): an element was removed without a trace in the
    /// history. The host schedules that micro action with the elements as
    /// they were before the call, but only when an element was removed (the
    /// count changed; otherwise upstream passes no elements), and then calls
    /// [`trigger_update`]: the scene is replaced after the store looked at
    /// it.
    pub update_scene_never: bool,
}

impl DrawingOutcome {
    /// Schedule a capture: as the store does, IMMEDIATELY wins over NEVER,
    /// which wins over EVENTUALLY.
    fn capture(&mut self, action: CaptureUpdateAction) {
        let rank = |a: Option<CaptureUpdateAction>| match a {
            Some(CaptureUpdateAction::Immediately) => 2,
            Some(CaptureUpdateAction::Never) => 1,
            _ => 0,
        };
        if rank(Some(action)) > rank(self.capture) {
            self.capture = Some(action);
        }
    }

    /// `store.scheduleCapture()`.
    fn schedule_capture(&mut self) {
        self.scheduled_capture = true;
        self.capture(CaptureUpdateAction::Immediately);
    }

    /// Both outcomes, as one event's.
    pub fn merge(&mut self, other: DrawingOutcome) {
        if let Some(c) = other.capture {
            self.capture(c);
        }
        self.revert_tool |= other.revert_tool;
        self.scheduled_capture |= other.scheduled_capture;
        if other.selected_linear_element.is_some() {
            self.selected_linear_element = other.selected_linear_element;
        }
        if other.edit_text_in_container.is_some() {
            self.edit_text_in_container = other.edit_text_in_container;
        }
        self.update_scene_never |= other.update_scene_never;
    }
}

fn index_of(elements: &[Element], id: &str) -> Option<usize> {
    elements.iter().position(|e| e.id == id)
}

fn element_index(elements: &[Element], session: &DrawingSession) -> Option<usize> {
    session
        .element_id
        .as_deref()
        .and_then(|id| index_of(elements, id))
}

/// The selection with `id` added (`makeNextSelectedElementIds({...prev,
/// [id]: true})`).
fn select_also(selection: &mut ElementsState, id: &str) {
    selection.selected_element_ids.insert(id.to_owned());
}

/// `App.setActiveTool(tool)` for a drawing tool: the selection and an
/// unfinished line placed point by point are dropped.
///
/// DEVIATION: upstream clears `multiElement` but keeps a stale
/// `newElement`; the session ends here.
pub fn set_drawing_tool_active(
    selection: &mut ElementsState,
    session: &mut Option<DrawingSession>,
) -> DrawingOutcome {
    *selection = ElementsState::default();
    *session = None;
    DrawingOutcome::default()
}

/// A pointer went down with a drawing tool
/// (`handleCanvasPointerDown`): a second finger discards or ends a short
/// freedraw stroke, otherwise the selection is cleared and the tool starts
/// its element, adds a point to a line being placed, or finishes it.
pub fn drawing_pointer_down(
    elements: &mut Vec<Element>,
    selection: &mut ElementsState,
    session: &mut Option<DrawingSession>,
    tool: DrawingTool,
    pointer: DrawingPointer,
    ctx: &DrawingContext<'_>,
    env: &mut dyn Env,
) -> DrawingOutcome {
    let mut outcome = DrawingOutcome::default();

    // another pointer is down (a second finger): its gesture ends as its
    // pointer up would (`maybeCleanupAfterMissingPointerUp`), and this one
    // draws nothing (`gesture.pointers.size > 1`)
    if session
        .as_ref()
        .is_some_and(DrawingSession::is_pointer_down)
    {
        // `this.state` as the event started
        let stale = session.clone();
        outcome.merge(drawing_pointer_up(
            elements, selection, session, pointer, ctx, env, false,
        ));
        // a second finger on a freedraw stroke: a short stroke is likely a
        // spike and is discarded, a longer one is kept
        if pointer.pointer_type == PointerType::Touch {
            if let Some(id) = stale
                .filter(|s| s.tool == DrawingTool::Freedraw)
                .and_then(|s| s.element_id)
            {
                if let Some(i) = index_of(elements, &id) {
                    if elements[i].points().map_or(0, <[Point]>::len) < 10 {
                        elements.remove(i);
                    }
                }
                selection.selected_element_ids.remove(&id);
                *session = None;
                outcome.update_scene_never = true;
            }
        }
        return outcome;
    }

    let origin = [pointer.x, pointer.y];
    let pointer_down = PointerDown {
        origin,
        origin_in_grid: get_grid_point(origin[0], origin[1], pointer.grid(ctx)),
        last_coords: origin,
        drag_has_occurred: false,
    };

    // `clearSelectionIfNotUsingSelection`, a batched state update: an
    // action finishing the line in this pointer down computes its result
    // from the selection before it, and that result wins
    let before_clear = selection.clone();
    app_selection::clear(selection);

    // in pen mode, touch doesn't draw (`allowOnPointerDown`)
    if ctx.pen_mode && pointer.pointer_type == PointerType::Touch {
        return outcome;
    }

    if tool.is_linear() {
        if let Some(s) = session
            .as_mut()
            .filter(|s| s.multi && s.element_id.is_some())
        {
            s.pointer = Some(pointer_down);
            s.last_pointer_down_with = pointer.pointer_type;
            return linear_pointer_down_on_multi_element(
                elements,
                selection,
                before_clear,
                session,
                pointer,
                ctx,
                env,
            );
        }
    }

    let new_session = |element_id: String, linear: Option<LinearElementEditor>| DrawingSession {
        tool,
        element_id: Some(element_id),
        multi: false,
        pointer: Some(pointer_down.clone()),
        linear,
        last_pointer_down_with: pointer.pointer_type,
        suggested_binding: None,
    };

    let style = ctx.style;
    match tool {
        DrawingTool::Freedraw => {
            // no grid for strokes
            let [x, y] = origin;
            let frame_id = top_layer_frame_id(elements, [x, y], ctx);
            let simulate_pressure = pointer.pressure == 0.5;
            let opts = ElementOpts {
                x,
                y,
                stroke_color: style.stroke_color.clone(),
                background_color: style.background_color.clone(),
                fill_style: style.fill_style.clone(),
                stroke_width: style.stroke_width_for("freedraw"),
                stroke_style: style.stroke_style.clone(),
                roughness: style.roughness,
                opacity: style.opacity,
                roundness: None,
                locked: false,
                frame_id,
                ..ElementOpts::default()
            };
            let stroke_options = StrokeOptions {
                variability: style.stroke_variability.clone(),
                streamline: if pointer.pointer_type != PointerType::Mouse {
                    DEFAULT_STROKE_STREAMLINE_PRECISE
                } else {
                    DEFAULT_STROKE_STREAMLINE
                },
                extra: Map::new(),
            };
            let element = new_free_draw_element(
                &opts,
                vec![[0.0, 0.0]],
                if simulate_pressure {
                    Vec::new()
                } else {
                    vec![pointer.pressure]
                },
                simulate_pressure,
                Some(stroke_options),
                env,
            );
            let id = element.id.clone();
            insert(elements, element, env);
            selection.selected_element_ids.remove(&id);
            *session = Some(new_session(id, None));
        }
        DrawingTool::Line | DrawingTool::Arrow => {
            let [x, y] = pointer_down.origin_in_grid;
            let frame_id = top_layer_frame_id(elements, [x, y], ctx);
            let type_name = tool.as_str();
            let opts = ElementOpts {
                x,
                y,
                stroke_color: style.stroke_color.clone(),
                background_color: style.background_color.clone(),
                fill_style: style.fill_style.clone(),
                stroke_width: style.stroke_width_for(type_name),
                stroke_style: style.stroke_style.clone(),
                roughness: style.roughness,
                opacity: style.opacity,
                locked: false,
                frame_id,
                ..ElementOpts::default()
            };
            let mut element = if tool == DrawingTool::Arrow {
                new_arrow_element(
                    &ElementOpts {
                        roundness: (style.arrow_type == ArrowType::Round).then_some(Roundness {
                            kind: roundness_type::PROPORTIONAL_RADIUS,
                            value: None,
                        }),
                        ..opts
                    },
                    &ArrowOpts {
                        points: Vec::new(),
                        start_arrowhead: style.start_arrowhead.clone(),
                        end_arrowhead: style.end_arrowhead.clone(),
                        elbowed: style.arrow_type == ArrowType::Elbow,
                        fixed_segments: (style.arrow_type == ArrowType::Elbow).then(Vec::new),
                    },
                    env,
                )
            } else {
                new_line_element(
                    &ElementOpts {
                        roundness: (style.roundness == Edges::Round).then_some(Roundness {
                            kind: roundness_type::PROPORTIONAL_RADIUS,
                            value: None,
                        }),
                        ..opts
                    },
                    Vec::new(),
                    false,
                    env,
                )
            };
            let point = pointer_down.origin;
            let bound_element_id = ctx
                .is_binding_enabled(Some(&pointer))
                .then(|| {
                    get_hovered_element_for_binding(
                        point,
                        ElementsMap::non_deleted(elements),
                        ctx.zoom,
                    )
                })
                .flatten()
                .map(|e| e.id.clone());
            mutate_element(&mut element, env, |e| {
                if let Some(points) = e.points_mut() {
                    *points = vec![[0.0, 0.0], [0.0, 0.0]];
                }
            });
            let id = element.id.clone();
            let mut linear = LinearElementEditor::new_end_selected(&element);
            let is_arrow = is_arrow_element(&element);
            let elbowed = is_elbow_arrow(&element);
            insert(elements, element, env);
            if is_arrow {
                // Do the initial binding so the binding strategy has the
                // initial state
                let mut dragging = PointsPositionUpdates::new();
                dragging.insert(0, PointUpdate::new([0.0, 0.0]));
                bind_or_unbind_binding_element(
                    elements,
                    &id,
                    &dragging,
                    point[0],
                    point[1],
                    &ctx.binding_state(Some(&pointer), None),
                    &BindingStrategyOpts {
                        new_arrow: true,
                        alt_key: pointer.modifiers.alt,
                        initial_binding: true,
                        angle_locked: pointer.modifiers.shift,
                        ..Default::default()
                    },
                    env,
                );
            }
            let map = ElementsMap::non_deleted(elements);
            let arrow = map.get(&id);
            let start_binding = arrow.and_then(|a| a.linear()?.start_binding.as_ref());
            let elbow_drag_enclosing_ids = if elbowed {
                get_elbow_drag_enclosing_ids(
                    pointer_down.origin_in_grid,
                    start_binding,
                    map,
                    ctx.zoom,
                )
            } else {
                None
            };
            // An elbow arrow's start bound inside (Alt held, or started inside an
            // enclosing element) has no midpoints to snap to
            let starts_inside =
                elbowed && start_binding.is_some_and(|b| b.mode == BindMode::Inside);
            let suggested_binding = bound_element_id
                .filter(|_| is_arrow)
                .and_then(|bound_id| map.get(&bound_id))
                .map(|bound| SuggestedBinding {
                    element_id: bound.id.clone(),
                    inside: starts_inside,
                    mid_point: if starts_inside {
                        None
                    } else {
                        get_snap_outline_mid_point(point, bound, map, ctx.zoom, elbowed)
                    },
                });

            if !ctx.tool_locked {
                *selection = ElementsState::with_selected([id.clone()]);
            }
            outcome.selected_linear_element = Some(Some(id.clone()));
            linear.initial_state.binding = BindingInitialState {
                origin: Some(point),
                arrow_start_is_inside: pointer.modifiers.alt,
                elbow_drag_enclosing_ids,
                ..Default::default()
            };
            *session = Some(DrawingSession {
                suggested_binding,
                ..new_session(id, Some(linear))
            });
        }
        DrawingTool::Frame | DrawingTool::MagicFrame => {
            let [x, y] = pointer_down.origin_in_grid;
            let opts = ElementOpts {
                x,
                y,
                opacity: style.opacity,
                locked: false,
                stroke_color: FRAME_STROKE_COLOR.into(),
                stroke_width: FRAME_STROKE_WIDTH,
                stroke_style: StrokeStyle::Solid,
                fill_style: FillStyle::Solid,
                roughness: 0.0,
                roundness: None,
                background_color: "transparent".into(),
                ..ElementOpts::default()
            };
            let element = if tool == DrawingTool::Frame {
                new_frame_element(&opts, None, env)
            } else {
                new_magic_frame_element(&opts, None, env)
            };
            let id = element.id.clone();
            insert(elements, element, env);
            *session = Some(new_session(id, None));
        }
        DrawingTool::Rectangle
        | DrawingTool::Diamond
        | DrawingTool::Ellipse
        | DrawingTool::StickyNote => {
            let [x, y] = pointer_down.origin_in_grid;
            let frame_id = top_layer_frame_id(elements, [x, y], ctx);
            let type_name = tool.as_str();
            let sticky = tool == DrawingTool::StickyNote;
            let opts = ElementOpts {
                x,
                y,
                stroke_color: if sticky {
                    style.stickynote_stroke_color.clone()
                } else {
                    style.stroke_color.clone()
                },
                background_color: if sticky {
                    style.stickynote_background_color.clone()
                } else {
                    style.background_color.clone()
                },
                fill_style: style.fill_style.clone(),
                stroke_width: style.stroke_width_for(type_name),
                stroke_style: style.stroke_style.clone(),
                roughness: style.roughness,
                opacity: style.opacity,
                roundness: style.roundness_for(type_name),
                locked: false,
                frame_id,
                ..ElementOpts::default()
            };
            let element = match tool {
                DrawingTool::StickyNote => new_sticky_note_element(&opts, None, env),
                DrawingTool::Diamond => new_element(GenericElementType::Diamond, &opts, env),
                DrawingTool::Ellipse => new_element(GenericElementType::Ellipse, &opts, env),
                _ => new_element(GenericElementType::Rectangle, &opts, env),
            };
            let id = element.id.clone();
            insert(elements, element, env);
            *session = Some(new_session(id, None));
        }
    }
    outcome
}

/// `App.insertNewElement(element)`.
fn insert(elements: &mut Vec<Element>, element: Element, env: &mut dyn Env) {
    // DEVIATION: an index that can't be generated leaves the order to the
    // next sync, as `syncMovedIndices` failing does
    let _ = insert_new_element(elements, element, env);
    trigger_update(env);
}

/// `App.getTopLayerFrameAtSceneCoords(point)?.id`.
fn top_layer_frame_id(
    elements: &[Element],
    point: Point,
    ctx: &DrawingContext<'_>,
) -> Option<String> {
    get_top_layer_frame_at_scene_coords(
        elements,
        point,
        TopLayerFrameOptions {
            exclude_element_ids: None,
            current_frame_id: None,
        },
        ctx.hit_test,
    )
    .map(|i| elements[i].id.clone())
}

/// The `multiElement` branch of `handleLinearElementOnPointerDown`: a click
/// while placing a line's points closes a loop, finishes an elbow arrow,
/// finishes the line when on its last point, or else selects it (pointer
/// up then places the point).
#[allow(clippy::too_many_arguments)]
fn linear_pointer_down_on_multi_element(
    elements: &mut [Element],
    selection: &mut ElementsState,
    before_clear: ElementsState,
    session: &mut Option<DrawingSession>,
    pointer: DrawingPointer,
    ctx: &DrawingContext<'_>,
    env: &mut dyn Env,
) -> DrawingOutcome {
    let s = session.as_mut().expect("checked by the caller");
    let Some(i) = element_index(elements, s) else {
        *session = None;
        return DrawingOutcome::default();
    };
    let element = &elements[i];
    let points = element.points().unwrap_or(&[]).to_vec();

    // finalize if completing a loop
    if is_line_element(element) && is_path_a_loop(&points, ctx.zoom) {
        if let Some(l) = s.linear.as_mut() {
            l.last_committed_point = points.last().copied();
            l.last_point_is_committed = true;
            l.initial_state.last_clicked_point = -1;
        }
        *selection = before_clear;
        return action_finalize(elements, selection, session, None, ctx, env);
    }

    // elbow arrows are placed by their start and end only
    if is_elbow_arrow(element) && points.len() > 1 {
        *selection = before_clear;
        return action_finalize(elements, selection, session, Some(pointer), ctx, env);
    }

    // how the end being placed would bind
    let (start, end) = if is_arrow_element(element) && ctx.is_binding_enabled(Some(&pointer)) {
        let mut dragging = PointsPositionUpdates::new();
        if let Some(&last) = points.last() {
            dragging.insert(points.len() - 1, PointUpdate::new(last));
        }
        let initial = s.linear.as_ref().map(|l| &l.initial_state.binding);
        get_binding_strategy_for_dragging_binding_element_endpoints(
            element,
            &dragging,
            pointer.x,
            pointer.y,
            ElementsMap::non_deleted(elements),
            &ctx.binding_state(Some(&pointer), initial),
            &BindingStrategyOpts {
                new_arrow: s.element_id.is_some(),
                ..Default::default()
            },
        )
    } else {
        (BindingStrategy::Keep, BindingStrategy::Keep)
    };
    let map = ElementsMap::non_deleted(elements);
    // Auto-confirm when both ends bind to the same element and the end
    // point lands on the outline rather than inside it
    let end_outside_same_element = match (&start, &end) {
        (
            BindingStrategy::Bind {
                element_id: start_id,
                ..
            },
            BindingStrategy::Bind {
                element_id: end_id,
                focus_point,
                ..
            },
        ) => {
            start_id == end_id
                && map
                    .get(end_id)
                    .is_some_and(|e| !is_point_in_element(*focus_point, e, map))
        }
        _ => false,
    };
    let bound_outside_from_elsewhere = end.mode() == Some(&BindMode::Orbit)
        && element
            .linear()
            .and_then(|l| l.start_binding.as_ref())
            .map(|b| b.element_id.as_str())
            != end.element_id();
    let [rx, ry] = [element.x, element.y];
    let last_committed_point_is_inside_commit_zone = s
        .linear
        .as_ref()
        .and_then(|l| l.last_committed_point)
        .is_some_and(|p| {
            let origin = s
                .pointer
                .as_ref()
                .map_or([pointer.x, pointer.y], |p| p.origin);
            point_distance([origin[0] - rx, origin[1] - ry], p) < LINE_CONFIRM_THRESHOLD
        });
    if bound_outside_from_elsewhere // Outside -> orbit: Bind immediately
        || end_outside_same_element // End outside the start's element: Bind immediately
        || (points.len() > 1 && last_committed_point_is_inside_commit_zone)
    {
        *selection = before_clear;
        return action_finalize(elements, selection, session, Some(pointer), ctx, env);
    }

    let id = element.id.clone();
    select_also(selection, &id);
    DrawingOutcome::default()
}

/// The pointer moved with the button down (`onPointerMoveFromPointerDownHandler`
/// for the element being drawn): a shape follows the pointer, a stroke
/// gets a point, a line's dragged point moves.
pub fn drawing_pointer_move(
    elements: &mut [Element],
    session: &mut Option<DrawingSession>,
    pointer: DrawingPointer,
    ctx: &DrawingContext<'_>,
    env: &mut dyn Env,
) -> DrawingOutcome {
    let outcome = DrawingOutcome::default();
    let Some(s) = session.as_mut() else {
        return outcome;
    };
    // nothing to drag after a click that finished a line
    let Some(i) = element_index(elements, s) else {
        return outcome;
    };
    let Some(pd) = s.pointer.as_mut() else {
        return outcome;
    };
    let [grid_x, grid_y] = get_grid_point(pointer.x, pointer.y, pointer.grid(ctx));

    if s.tool == DrawingTool::Freedraw {
        let element = &elements[i];
        let points = element.points().unwrap_or(&[]);
        let dx = pointer.x - element.x;
        let dy = pointer.y - element.y;
        let discard_point = points.last().is_some_and(|p| p[0] == dx && p[1] == dy);
        if !discard_point {
            mutate_element(&mut elements[i], env, |e| {
                if let ElementData::Freedraw(f) = &mut e.data {
                    f.points.push([dx, dy]);
                    if !f.simulate_pressure {
                        f.pressures.push(pointer.pressure);
                    }
                }
            });
        }
    } else if is_linear_element(&elements[i]) && !elements[i].is_deleted {
        pd.drag_has_occurred = true;
        let n = elements[i].points().map_or(0, <[Point]>::len);
        let linear = s
            .linear
            .get_or_insert_with(|| LinearElementEditor::new(&elements[i], false));
        let last_clicked_point = linear.initial_state.last_clicked_point;
        if last_clicked_point < 0 || last_clicked_point as usize >= n {
            // upstream warns "Last clicked point is out of bounds" and
            // fixes it
            linear.selected_points_indices = Some(vec![n - 1]);
            linear.initial_state.prev_selected_points_indices = None;
            linear.initial_state.last_clicked_point = (n - 1) as isize;
            linear.hover_point_index = (n - 1) as isize;
        }
        let (next, suggested_binding) = handle_point_dragging(
            elements,
            i,
            linear,
            s.suggested_binding.as_ref(),
            [grid_x, grid_y],
            &pointer,
            &ctx.drag(),
            env,
        );
        *linear = next;
        s.suggested_binding = suggested_binding;
    } else {
        pd.last_coords = [pointer.x, pointer.y];
        let pd = pd.clone();
        maybe_drag_new_generic_element(elements, i, s.tool, &pd, pointer, ctx, env);
    }
    outcome
}

/// `App.maybeDragNewGenericElement`: the new shape spans from the pointer
/// down position to the pointer, both on the grid.
fn maybe_drag_new_generic_element(
    elements: &mut [Element],
    index: usize,
    tool: DrawingTool,
    pd: &PointerDown,
    pointer: DrawingPointer,
    ctx: &DrawingContext<'_>,
    env: &mut dyn Env,
) {
    let [x, y] = pd.last_coords;
    let [grid_x, grid_y] = get_grid_point(x, y, pointer.grid(ctx));
    let [origin_x, origin_y] = pd.origin_in_grid;
    let sticky = tool == DrawingTool::StickyNote;
    let shift = pointer.modifiers.shift;
    drag_new_element(
        &mut elements[index],
        DragNewElementOpts {
            element_type: tool.as_str(),
            origin_x,
            origin_y,
            x: grid_x,
            y: grid_y,
            width: (origin_x - grid_x).abs(),
            height: (origin_y - grid_y).abs(),
            // sticky notes are proportional by default, Shift frees them
            should_maintain_aspect_ratio: if sticky { !shift } else { shift },
            should_resize_from_center: pointer.modifiers.alt,
        },
        env,
    );
}

/// The arguments of [`drag_new_element`].
#[derive(Clone, Copy, Debug)]
pub struct DragNewElementOpts<'a> {
    /// `activeTool.type`.
    pub element_type: &'a str,
    pub origin_x: f64,
    pub origin_y: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub should_maintain_aspect_ratio: bool,
    pub should_resize_from_center: bool,
}

/// `dragNewElement` (`element/src/dragElements.ts`) for shapes: the new
/// element spans from the origin to (x, y), square (or a 15° line) when
/// keeping the aspect ratio, doubled about the origin when resizing from
/// the center. A zero width or height leaves it as it is.
///
/// DEVIATION: text elements and the image aspect ratio and snap offset
/// (`widthAspectRatio`, `originOffset`) are not handled.
pub fn drag_new_element(element: &mut Element, opts: DragNewElementOpts<'_>, env: &mut dyn Env) {
    let DragNewElementOpts {
        element_type,
        origin_x,
        origin_y,
        x,
        y,
        mut width,
        mut height,
        ..
    } = opts;
    if opts.should_maintain_aspect_ratio && element_type != "selection" {
        // the pointer "sticks" to the side it moved furthest along
        if (y - origin_y).abs() > (x - origin_x).abs() {
            let (w, h) = get_perfect_element_size(
                element_type,
                height,
                if x < origin_x { -width } else { width },
            );
            width = w;
            height = h;
        } else {
            let (w, h) = get_perfect_element_size(
                element_type,
                width,
                if y < origin_y { -height } else { height },
            );
            width = w;
            height = h;
        }
        if height < 0.0 {
            height = -height;
        }
    }

    let mut new_x = if x < origin_x {
        origin_x - width
    } else {
        origin_x
    };
    let mut new_y = if y < origin_y {
        origin_y - height
    } else {
        origin_y
    };

    if opts.should_resize_from_center {
        width += width;
        height += height;
        new_x = origin_x - width / 2.0;
        new_y = origin_y - height / 2.0;
    }

    if width != 0.0 && height != 0.0 {
        mutate_element(element, env, |e| {
            e.x = new_x;
            e.y = new_y;
            e.width = width;
            e.height = height;
        });
    }
}

/// `getPerfectElementSize(elementType, width, height)`: a square, or for
/// lines a horizontal, vertical or 15°-step diagonal.
pub fn get_perfect_element_size(element_type: &str, width: f64, height: f64) -> (f64, f64) {
    let abs_width = width.abs();
    let abs_height = height.abs();
    let (mut width, mut height) = (width, height);
    if matches!(element_type, "line" | "arrow" | "freedraw") {
        let locked_angle =
            jsmath::round(jsmath::atan(abs_height / abs_width) / SHIFT_LOCKING_ANGLE)
                * SHIFT_LOCKING_ANGLE;
        if locked_angle == 0.0 {
            height = 0.0;
        } else if locked_angle == std::f64::consts::PI / 2.0 {
            width = 0.0;
        } else {
            let h = abs_width * jsmath::tan(locked_angle) * js_sign(height);
            // `|| height`: NaN and 0 fall back
            height = if h == 0.0 || h.is_nan() { height } else { h };
        }
    } else if element_type != "selection" {
        height = abs_width * js_sign(height);
    }
    (width, height)
}

/// `Math.sign`.
fn js_sign(x: f64) -> f64 {
    if x.is_nan() {
        f64::NAN
    } else if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x
    }
}

/// `getLockedLinearCursorAlignSize(originX, originY, x, y, customAngle)`:
/// the offset from the origin to the pointer, projected on the nearest
/// 15° direction (or on `custom_angle` when close to it).
pub fn get_locked_linear_cursor_align_size(
    origin_x: f64,
    origin_y: f64,
    x: f64,
    y: f64,
    custom_angle: Option<f64>,
) -> (f64, f64) {
    let mut width = x - origin_x;
    let mut height = y - origin_y;

    let angle = jsmath::atan2(height, width);
    let mut locked_angle = jsmath::round(angle / SHIFT_LOCKING_ANGLE) * SHIFT_LOCKING_ANGLE;

    // `if (customAngle)`: 0 counts as none
    if let Some(custom) = custom_angle.filter(|a| *a != 0.0 && !a.is_nan()) {
        let lower = (custom / SHIFT_LOCKING_ANGLE).floor() * SHIFT_LOCKING_ANGLE;
        if radians_between_angles(angle, lower, lower + SHIFT_LOCKING_ANGLE) {
            if radians_difference(angle, custom) < SHIFT_LOCKING_ANGLE / 6.0 {
                locked_angle = custom;
            } else if normalize_radians(angle) > normalize_radians(custom) {
                locked_angle = lower + SHIFT_LOCKING_ANGLE;
            } else {
                locked_angle = lower;
            }
        }
    }

    if locked_angle == 0.0 {
        height = 0.0;
    } else if locked_angle == std::f64::consts::PI / 2.0 {
        width = 0.0;
    } else {
        // locked angle line, y = mx + b => mx - y + b = 0
        let a1 = jsmath::tan(locked_angle);
        let b1 = -1.0;
        let c1 = origin_y - a1 * origin_x;
        // line through cursor, perpendicular to locked angle line
        let a2 = -1.0 / a1;
        let b2 = -1.0;
        let c2 = y - a2 * x;
        // intersection of the two lines above
        let intersect_x = (b1 * c2 - b2 * c1) / (a1 * b2 - a2 * b1);
        let intersect_y = (c1 * a2 - c2 * a1) / (a1 * b2 - a2 * b1);
        width = intersect_x - origin_x;
        height = intersect_y - origin_y;
    }
    (width, height)
}

/// `normalizeRadians` (`math/src/angle.ts`).
fn normalize_radians(angle: f64) -> f64 {
    crate::geometry::math::angle::normalize_radians(angle)
}

/// `radiansBetweenAngles(a, min, max)` (`math/src/angle.ts`).
fn radians_between_angles(a: f64, min: f64, max: f64) -> bool {
    let a = normalize_radians(a);
    let min = normalize_radians(min);
    let max = normalize_radians(max);
    if min < max {
        return a >= min && a <= max;
    }
    // the range wraps around the 0 angle
    a >= min || a <= max
}

/// `radiansDifference(a, b)` (`math/src/angle.ts`).
fn radians_difference(a: f64, b: f64) -> f64 {
    let a = normalize_radians(a);
    let b = normalize_radians(b);
    let mut diff = a - b;
    if diff < -std::f64::consts::PI {
        diff += 2.0 * std::f64::consts::PI;
    } else if diff > std::f64::consts::PI {
        diff -= 2.0 * std::f64::consts::PI;
    }
    diff.abs()
}

/// Whether [`drawing_hover`] at `pointer` adds a point: upstream then
/// captures the scene (`store.scheduleCapture()` and a `flushSync` commit)
/// before the point is added, so the host commits with
/// `CaptureUpdateAction::Immediately` before calling [`drawing_hover`].
pub fn drawing_hover_adds_point(
    elements: &[Element],
    session: &Option<DrawingSession>,
    pointer: &DrawingPointer,
) -> bool {
    let Some(s) = session.as_ref().filter(|s| s.multi && s.pointer.is_none()) else {
        return false;
    };
    let (Some(index), Some(linear)) = (element_index(elements, s), s.linear.as_ref()) else {
        return false;
    };
    let element = &elements[index];
    let Some(&last_point) = element.points().and_then(<[Point]>::last) else {
        return false;
    };
    let local_pointer = [pointer.x - element.x, pointer.y - element.y];
    linear.last_point_is_committed
        && point_distance(local_pointer, last_point) >= LINE_CONFIRM_THRESHOLD
}

/// The pointer moved with the button up (`handleCanvasPointerMove`) while
/// a line is placed point by point: past the commit zone of the last
/// placed point a new point follows the pointer (capture the scene first:
/// [`drawing_hover_adds_point`]), back inside it that point is dropped.
pub fn drawing_hover(
    elements: &mut [Element],
    session: &mut Option<DrawingSession>,
    pointer: DrawingPointer,
    ctx: &DrawingContext<'_>,
    env: &mut dyn Env,
) -> DrawingOutcome {
    let outcome = DrawingOutcome::default();
    let Some(s) = session.as_mut().filter(|s| s.multi && s.pointer.is_none()) else {
        return outcome;
    };
    let Some(index) = element_index(elements, s) else {
        return outcome;
    };
    let Some(linear) = s.linear.as_mut() else {
        return outcome;
    };
    let element = &elements[index];
    let [rx, ry] = [element.x, element.y];
    let points = element.points().unwrap_or(&[]).to_vec();
    let Some(&last_point) = points.last() else {
        return outcome;
    };
    let local_pointer = [pointer.x - rx, pointer.y - ry];

    if linear.last_point_is_committed {
        // past the commit zone, a point is added to follow the pointer
        if point_distance(local_pointer, last_point) >= LINE_CONFIRM_THRESHOLD {
            // the host captured the scene already
            // ([`drawing_hover_adds_point`])
            linear.last_committed_point = Some(last_point);
            linear.selected_points_indices = Some(vec![points.len()]);
            linear.initial_state.last_clicked_point = points.len() as isize;
            mutate_element(&mut elements[index], env, |e| {
                if let Some(p) = e.points_mut() {
                    p.push(local_pointer);
                }
            });
            linear.last_point_is_committed = false;
        }
        // inside the commit zone with no uncommitted point: nothing to do
    } else if points.len() > 2
        && linear
            .last_committed_point
            .is_some_and(|c| point_distance(local_pointer, c) < LINE_CONFIRM_THRESHOLD)
    {
        // back in the commit zone: the uncommitted point goes
        mutate_element(&mut elements[index], env, |e| {
            if let Some(p) = e.points_mut() {
                p.pop();
            }
        });
        let new_last = points.len() - 2;
        if let Some(sel) = linear.selected_points_indices.as_mut() {
            let mut next: Vec<usize> = Vec::new();
            for i in sel.iter().map(|&i| i.min(new_last)) {
                if !next.contains(&i) {
                    next.push(i);
                }
            }
            *sel = next;
        }
        linear.last_committed_point = Some(points[new_last]);
        linear.last_point_is_committed = true;
        linear.initial_state.last_clicked_point = new_last as isize;
    } else {
        // (upstream looks up the arrow's hovered element here only for the
        // `COMPLEX_BINDINGS` bind modes)
        handle_pointer_move_of_last_point(
            elements,
            index,
            linear,
            &mut s.suggested_binding,
            pointer,
            ctx,
            env,
        );
    }
    outcome
}

/// `LinearElementEditor.handlePointerMove`: the last point follows the
/// pointer (locked to 15° steps with Shift), binding an arrow's end.
fn handle_pointer_move_of_last_point(
    elements: &mut [Element],
    index: usize,
    linear: &mut LinearElementEditor,
    suggested_binding: &mut Option<SuggestedBinding>,
    pointer: DrawingPointer,
    ctx: &DrawingContext<'_>,
    env: &mut dyn Env,
) {
    let points = elements[index].points().unwrap_or(&[]).to_vec();
    if points.len() < 2 {
        return;
    }
    let idx = points.len() - 1;
    let point = points[idx];
    let pivot = points[idx - 1];
    let custom_line_angle = linear
        .custom_line_angle
        .unwrap_or_else(|| determine_custom_linear_angle(pivot, point));
    let angle_locked = pointer.modifiers.shift;
    let scene_pointer = [pointer.x, pointer.y];
    let drag_ctx = ctx.drag();
    let delta = dragged_point_delta(
        elements,
        index,
        pivot,
        point,
        scene_pointer,
        // `pointerOffset` is zero for a new element
        [0.0, 0.0],
        custom_line_angle,
        angle_locked,
        &pointer,
        &drag_ctx,
    );
    let updates_suggested_binding = drag_points(
        elements,
        index,
        linear,
        &[idx],
        delta,
        scene_pointer,
        &pointer,
        angle_locked,
        suggested_binding.as_ref(),
        &drag_ctx,
        env,
    );
    linear.last_point_is_committed = false;

    // (moving the arrow above the element it binds to reorders the elements)
    let index = ElementsMap::non_deleted(elements)
        .index_of(&linear.element_id)
        .unwrap_or(index);
    // Set the suggested binding from the updates if available
    let element = &elements[index];
    let next_suggested_binding =
        if is_arrow_element(element) && !element.locked && ctx.is_binding_enabled(Some(&pointer)) {
            updates_suggested_binding.clone()
        } else {
            None
        };

    // PERF: upstream skips the state update when nothing it shows changed
    if linear.custom_line_angle == Some(custom_line_angle)
        && linear.initial_state.binding.alt_focus_point.is_some()
        && next_suggested_binding.as_ref().map_or(true, |b| {
            // `isShallowEqual`: a midpoint is a new array each time
            suggested_binding.as_ref().is_some_and(|prev| {
                prev.element_id == b.element_id
                    && prev.inside == b.inside
                    && prev.mid_point.is_none()
                    && b.mid_point.is_none()
            })
        })
    {
        return;
    }

    let start_bindable = if is_arrow_element(element) {
        bound_element_id(element, StartOrEnd::Start)
    } else {
        None
    };
    linear.custom_line_angle = Some(custom_line_angle);
    if linear.initial_state.binding.alt_focus_point.is_none() {
        if let Some(bindable) = start_bindable
            .filter(|id| updates_suggested_binding.as_ref().map(|b| &b.element_id) != Some(id))
        {
            let id = element.id.clone();
            linear.initial_state.binding.alt_focus_point =
                alt_focus_point(elements, &id, &bindable, angle_locked, &drag_ctx);
        }
    }
    *suggested_binding = next_suggested_binding;
}

/// The pointer went up (`onPointerUpFromPointerDownHandler` for a drawing
/// tool): a stroke ends; a tap or short drag with the line tools draws a
/// fixed-length line (touch) or starts placing points (mouse), a longer
/// drag finishes the line; a sticky note gets its final size; an
/// invisibly small shape is removed; a frame takes in the elements inside
/// it; the new element is selected unless the tool is locked.
///
/// `genuine` is false when the gesture ends some other way (a second
/// pointer went down, the system cancelled the pointer): upstream then
/// leaves the tool as it is, where a click of the tool would revert it.
pub fn drawing_pointer_up(
    elements: &mut Vec<Element>,
    selection: &mut ElementsState,
    session: &mut Option<DrawingSession>,
    pointer: DrawingPointer,
    ctx: &DrawingContext<'_>,
    env: &mut dyn Env,
    genuine: bool,
) -> DrawingOutcome {
    let mut outcome = DrawingOutcome::default();
    let Some(s) = session.as_mut() else {
        return outcome;
    };
    let tool = s.tool;
    let Some(pd) = s.pointer.take() else {
        return outcome;
    };
    // `newElement` and `multiElement` when the pointer went up
    let new_element_index = element_index(elements, s);
    let multi = s.multi;

    // `selectedLinearElement` of a line placed point by point: the point
    // placed is committed
    if let (Some(i), Some(linear)) = (new_element_index, s.linear.as_mut()) {
        if is_elbow_arrow(&elements[i]) {
            normalize_elbow_arrow(elements, i, env);
        }
        if multi && is_linear_element(&elements[i]) {
            linear.last_committed_point = elements[i].points().and_then(|p| p.last().copied());
            linear.last_point_is_committed = true;
        }
    }

    let Some(i) = new_element_index else {
        // nothing being drawn (a click that finished a line): the click
        // still counts, and the tool reverts
        *session = None;
        outcome.schedule_capture();
        outcome.revert_tool = genuine && !ctx.tool_locked && tool != DrawingTool::Freedraw;
        return outcome;
    };

    if tool == DrawingTool::Freedraw {
        let element = &elements[i];
        let points = element.points().unwrap_or(&[]);
        let mut dx = pointer.x - element.x;
        let mut dy = pointer.y - element.y;
        // a dot must not count as infinitely small
        if points.first().is_some_and(|p| dx == p[0] && dy == p[1]) {
            dy += 0.0001;
            dx += 0.0001;
        }
        scene_mutate(&mut elements[i], env, |e| {
            if let ElementData::Freedraw(f) = &mut e.data {
                f.points.push([dx, dy]);
                f.pressures = if f.simulate_pressure {
                    Vec::new()
                } else {
                    let mut p = f.pressures.clone();
                    p.push(pointer.pressure);
                    p
                };
            }
        });
        return action_finalize(elements, selection, session, None, ctx, env);
    }

    if tool.is_linear() {
        let drag_distance = point_distance([pointer.x, pointer.y], pd.origin) * ctx.zoom;
        if (!pd.drag_has_occurred || drag_distance < MINIMUM_ARROW_SIZE) && !multi {
            if ctx.is_touch_screen {
                let fixed_delta_x = jsmath::min((ctx.viewport_width * 0.7) / ctx.zoom, 100.0);
                mutate_element(&mut elements[i], env, |e| {
                    e.x -= fixed_delta_x / 2.0;
                    if let Some(p) = e.points_mut() {
                        *p = vec![[0.0, 0.0], [fixed_delta_x, 0.0]];
                    }
                });
                return action_finalize(elements, selection, session, None, ctx, env);
            }
            // moving out of the commit zone will create the next point
            if let Some(s) = session.as_mut() {
                s.multi = true;
            }
        } else if pd.drag_has_occurred && !multi {
            outcome.schedule_capture();
            let id = elements[i].id.clone();
            outcome.merge(action_finalize(
                elements,
                selection,
                session,
                Some(pointer),
                ctx,
                env,
            ));
            if !ctx.tool_locked {
                outcome.revert_tool = true;
                select_also(selection, &id);
                outcome.selected_linear_element = Some(Some(id));
            }
            *session = None;
            trigger_update(env);
        }
        return outcome;
    }

    if tool == DrawingTool::StickyNote {
        sticky_note_pointer_up(elements, i, &pd, pointer, ctx, env);
        let id = elements[i].id.clone();
        outcome.schedule_capture();
        trigger_update(env);
        *session = None;
        if ctx.tool_locked {
            *selection = ElementsState::default();
            return outcome;
        }
        outcome.revert_tool = true;
        outcome.edit_text_in_container = Some(id);
        return outcome;
    }

    if is_invisibly_small_element(&elements[i]) {
        // removed without a trace in the history
        elements.remove(i);
        *session = None;
        outcome.update_scene_never = true;
        return outcome;
    }

    if is_frame_like_element(&elements[i]) {
        let frame = elements[i].clone();
        let inside: Vec<String> = {
            let map = ElementsMap::non_deleted(elements);
            get_elements_in_new_frame(elements, &frame, map)
                .into_iter()
                .map(|j| elements[j].id.clone())
                .collect()
        };
        add_elements_to_frame(elements, &inside, &frame.id, env);
        trigger_update(env);
    }

    // the frame may have moved in the order
    let Some(i) = index_of(elements, &elements_id(session)) else {
        *session = None;
        return outcome;
    };
    let (x, y, width, height) = get_normalized_dimensions(&elements[i]);
    mutate_element(&mut elements[i], env, |e| {
        e.x = x;
        e.y = y;
        e.width = width;
        e.height = height;
    });
    // the scene is drawn again
    trigger_update(env);

    let id = elements[i].id.clone();
    if !ctx.tool_locked {
        select_also(selection, &id);
    }
    outcome.schedule_capture();
    outcome.revert_tool = genuine && !ctx.tool_locked;
    *session = None;
    outcome
}

fn elements_id(session: &Option<DrawingSession>) -> String {
    session
        .as_ref()
        .and_then(|s| s.element_id.clone())
        .unwrap_or_default()
}

/// `scene.mutateElement(elbowArrow, {})`: an elbow arrow is routed again.
fn normalize_elbow_arrow(elements: &mut [Element], index: usize, env: &mut dyn Env) {
    let _ = scene_mutate_element(elements, index, env, &Map::new());
}

/// The sticky-note branch of `onPointerUpFromPointerDownHandler`: a click
/// gives the default square centered on the pointer, a drag keeps its size
/// (at least the minimum, square unless Shift), growing away from where it
/// started.
fn sticky_note_pointer_up(
    elements: &mut [Element],
    index: usize,
    pd: &PointerDown,
    pointer: DrawingPointer,
    ctx: &DrawingContext<'_>,
    env: &mut dyn Env,
) {
    let element = &elements[index];
    let zoom = ctx.zoom;
    let is_click =
        element.width * zoom < DRAGGING_THRESHOLD && element.height * zoom < DRAGGING_THRESHOLD;
    let (x, y, width, height) = if is_click {
        let size = DEFAULT_STICKY_NOTE_SIZE;
        // snapped after centering: half the default size need not be on
        // the grid
        let [x, y] = get_grid_point(
            pd.origin[0] - size / 2.0,
            pd.origin[1] - size / 2.0,
            pointer.grid(ctx),
        );
        (x, y, size, size)
    } else {
        // one line at the current font ceiling must fit
        let (min_width, min_height) =
            get_sticky_note_min_size(ctx.style.font_size, &ctx.style.font_family);
        let mut width = jsmath::max(element.width, min_width);
        let mut height = jsmath::max(element.height, min_height);
        if !pointer.modifiers.shift {
            // a plain drag is proportional (Shift frees it)
            width = jsmath::max(width, height);
            height = width;
        }
        let [ox, oy] = pd.origin_in_grid;
        (
            if element.x < ox {
                ox - width
            } else {
                element.x
            },
            if element.y < oy {
                oy - height
            } else {
                element.y
            },
            width,
            height,
        )
    };
    mutate_element(&mut elements[index], env, |e| {
        e.x = x;
        e.y = y;
        e.width = width;
        e.height = height;
        e.data = ElementData::StickyNote {
            base_height: height,
        };
    });
}

/// `getNormalizedDimensions(element)`: a negative width or height made
/// positive, moving `x`/`y` so the element stays in place.
pub fn get_normalized_dimensions(element: &Element) -> (f64, f64, f64, f64) {
    let (mut x, mut y, mut width, mut height) =
        (element.x, element.y, element.width, element.height);
    if element.width < 0.0 {
        width = element.width.abs();
        x = element.x - width;
    }
    if element.height < 0.0 {
        height = element.height.abs();
        y = element.y - height;
    }
    (x, y, width, height)
}

/// `isInvisiblySmallElement(element)`: a line with fewer than two points,
/// a two-point arrow whose ends coincide, or any other element with no
/// width and height.
pub fn is_invisibly_small_element(element: &Element) -> bool {
    if is_linear_element(element) || is_free_draw_element(element) {
        let points = element.points().unwrap_or(&[]);
        return points.len() < 2
            || (points.len() == 2
                && is_arrow_element(element)
                && points_equal(points[0], points[1], INVISIBLY_SMALL_ELEMENT_SIZE));
    }
    element.width == 0.0 && element.height == 0.0
}

/// `isValidPolygon(points)` (`typeChecks.ts`).
pub(crate) fn is_valid_polygon(points: &[Point]) -> bool {
    points.len() > 3 && points_equal_default(points[0], points[points.len() - 1])
}

/// `canBecomePolygon(points)` (`typeChecks.ts`).
fn can_become_polygon(points: &[Point]) -> bool {
    points.len() > 3 || (points.len() == 3 && !points_equal_default(points[0], points[2]))
}

/// `toggleLinePolygonState(element, true)` (`shape.ts`): the points closed
/// into a polygon (the last point merged into the first when close), or
/// `None` if they can't be.
pub(crate) fn close_line_polygon(points: &[Point]) -> Option<Vec<Point>> {
    if !can_become_polygon(points) {
        return None;
    }
    let mut updated = points.to_vec();
    let first = updated[0];
    let last = updated[updated.len() - 1];
    let distance = jsmath::hypot(first[0] - last[0], first[1] - last[1]);
    if distance > LINE_POLYGON_POINT_MERGE_DISTANCE || updated.len() < 4 {
        updated.push(first);
    } else {
        let n = updated.len();
        updated[n - 1] = first;
    }
    Some(updated)
}

/// `actionFinalize`: finishes the line, arrow or stroke being drawn. With a
/// pointer (a click or the end of a drag), the line editor's pointer up runs
/// and an invisibly small line is deleted. Without one (Enter, Escape, the
/// end of a stroke), a line placed point by point loses the point that
/// follows the pointer, a closed path is closed exactly, and the element is
/// selected unless the tool is locked; the tool reverts unless locked or
/// drawing freehand.
pub fn action_finalize(
    elements: &mut [Element],
    selection: &mut ElementsState,
    session: &mut Option<DrawingSession>,
    data: Option<DrawingPointer>,
    ctx: &DrawingContext<'_>,
    env: &mut dyn Env,
) -> DrawingOutcome {
    let mut outcome = DrawingOutcome::default();
    let Some(mut s) = session.take() else {
        // nothing being drawn: Enter and Escape don't finalize
        return outcome;
    };
    // `newElement` and `multiElement` become null; a pointer still down (a
    // click that finished the line) keeps its gesture, so that its pointer
    // up completes it
    if s.pointer.is_some() {
        *session = Some(DrawingSession {
            element_id: None,
            multi: false,
            linear: None,
            ..s.clone()
        });
    }
    let index = element_index(elements, &s);

    if let (Some(pointer), Some(linear), Some(i)) = (data, s.linear.as_mut(), index) {
        // `appState.selectedLinearElement` before the pointer up
        let initial = linear.initial_state.binding.clone();
        *linear = handle_pointer_up(elements, linear, pointer.modifiers.shift, ctx.zoom, env);
        let id = elements[i].id.clone();
        if is_arrow_element(&elements[i]) {
            // a new arrow binds its end
            let points = elements[i].points().unwrap_or(&[]);
            if let Some(last) = points.len().checked_sub(1) {
                let angle_locked = pointer.modifiers.shift;
                let point = if angle_locked {
                    points[last]
                } else {
                    create_point_at(
                        &elements[i],
                        ElementsMap::non_deleted(elements),
                        pointer.x,
                        pointer.y,
                        pointer.grid(ctx),
                    )
                };
                let mut dragged = PointsPositionUpdates::new();
                dragged.insert(last, PointUpdate::new(point));
                bind_or_unbind_binding_element(
                    elements,
                    &id,
                    &dragged,
                    pointer.x,
                    pointer.y,
                    &ctx.binding_state(Some(&pointer), Some(&initial)),
                    &BindingStrategyOpts {
                        new_arrow: true,
                        alt_key: pointer.modifiers.alt,
                        angle_locked,
                        grid_size: ctx.grid_size,
                        ..Default::default()
                    },
                    env,
                );
            }
        }
        remove_arrows_without_end_in_frame(elements, std::slice::from_ref(&id), env);
        let too_few = elements[i].points().map_or(0, <[Point]>::len) < 2;
        if is_invisibly_small_element(&elements[i]) {
            // upstream marks it deleted twice, keeping the second
            // (`newElementWith`)
            let _ = env.random_integer();
        }
        if too_few || is_invisibly_small_element(&elements[i]) {
            mutate_element(&mut elements[i], env, |e| e.is_deleted = true);
        }
        outcome.capture = Some(CaptureUpdateAction::Immediately);
        // `syncActionResult`
        trigger_update(env);
        outcome.selected_linear_element = Some((!ctx.tool_locked).then_some(id));
        return outcome;
    }

    let mut should_commit = true;
    // the element finalized: the one placed point by point, the stroke or
    // arrow drawn, or else the one selected element
    let element_id: Option<String> =
        if s.multi || s.tool == DrawingTool::Freedraw || s.tool == DrawingTool::Arrow {
            s.element_id.clone()
        } else if selection.selected_element_ids.len() == 1 {
            selection.selected_element_ids.iter().next().cloned()
        } else {
            None
        };
    let element_index = element_id.as_deref().and_then(|id| {
        ElementsMap::non_deleted(elements)
            .index_of(id)
            .filter(|&i| !elements[i].is_deleted)
    });

    if let Some(i) = element_index {
        let mut discard = false;
        // pen and mouse have hover
        let hover_line = s.linear.as_ref().filter(|_| {
            s.multi
                && !is_free_draw_element(&elements[i])
                && s.last_pointer_down_with != PointerType::Touch
        });
        if let Some(linear) = hover_line {
            let end_is_uncommitted =
                linear.last_committed_point.is_none() || !linear.last_point_is_committed;
            let initial = linear.initial_state.binding.clone();
            if end_is_uncommitted && is_elbow_arrow(&elements[i]) {
                // an elbow arrow with only its start placed is discarded (only
                // the start is bound by then, the end binds on the click)
                should_commit = false;
                let id = elements[i].id.clone();
                unbind_binding_element_in_scene(elements, &id, StartOrEnd::Start, true, env);
                discard = true;
            } else if end_is_uncommitted {
                should_commit = false;
                scene_mutate(&mut elements[i], env, |e| {
                    if let Some(p) = e.points_mut() {
                        p.pop();
                    }
                });
                // the arrow's new end binds again
                let element = &elements[i];
                let points = element.points().unwrap_or(&[]);
                let has_end_binding = element.linear().is_some_and(|l| l.end_binding.is_some());
                // after slicing the trailing point a <2-point arrow may be left
                if is_arrow_element(element) && has_end_binding && points.len() > 1 {
                    let last = points.len() - 1;
                    let mut dragged = PointsPositionUpdates::new();
                    dragged.insert(last, PointUpdate::new(points[last]));
                    let global_point = get_point_at_index_global_coordinates(
                        element,
                        -1,
                        ElementsMap::non_deleted(elements),
                    );
                    let id = element.id.clone();
                    bind_or_unbind_binding_element(
                        elements,
                        &id,
                        &dragged,
                        global_point[0],
                        global_point[1],
                        &ctx.binding_state(None, Some(&initial)),
                        &BindingStrategyOpts {
                            new_arrow: s.element_id.is_some(),
                            ..Default::default()
                        },
                        env,
                    );
                }
            }
        }

        if discard || is_invisibly_small_element(&elements[i]) {
            mutate_element(&mut elements[i], env, |e| e.is_deleted = true);
        }

        if is_linear_element(&elements[i]) || is_free_draw_element(&elements[i]) {
            // a closed path stays closed at any scale
            let points = elements[i].points().unwrap_or(&[]).to_vec();
            if is_path_a_loop(&points, ctx.zoom)
                && (is_line_element(&elements[i]) || is_free_draw_element(&elements[i]))
            {
                let first = points[0];
                scene_mutate(&mut elements[i], env, |e| {
                    if let Some(p) = e.points_mut() {
                        let n = p.len();
                        p[n - 1] = first;
                    }
                    if let ElementData::Line { polygon, .. } = &mut e.data {
                        *polygon = true;
                    }
                });
            }
            let points = elements[i].points().unwrap_or(&[]).to_vec();
            if is_line_element(&elements[i]) && !is_valid_polygon(&points) {
                scene_mutate(&mut elements[i], env, |e| {
                    if let ElementData::Line { polygon, .. } = &mut e.data {
                        *polygon = false;
                    }
                });
            }
        }
    }

    let element = element_index.map(|i| &elements[i]);
    let keep_active_tool =
        (ctx.tool_locked || s.tool == DrawingTool::Freedraw) && element.is_some();
    outcome.revert_tool = !keep_active_tool;
    if let Some(element) = element {
        if !ctx.tool_locked && s.tool != DrawingTool::Freedraw {
            select_also(selection, &element.id);
        }
        if is_linear_element(element) {
            outcome.selected_linear_element = Some(Some(element.id.clone()));
        }
    }
    outcome.capture = Some(if should_commit {
        CaptureUpdateAction::Immediately
    } else {
        CaptureUpdateAction::Never
    });
    // `syncActionResult`
    trigger_update(env);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::DeterministicEnv;

    fn close(a: f64, b: f64) -> bool {
        // `toBeCloseTo(b, 3)`
        (a - b).abs() < 0.5e-3
    }

    // Ported from `packages/element/tests/sizeHelpers.test.ts`.

    #[test]
    fn perfect_size_of_a_line_at_0_deg_has_no_height() {
        let (w, h) = get_perfect_element_size("line", 149.0, 10.0);
        assert!(close(w, 149.0) && close(h, 0.0));
    }

    #[test]
    fn perfect_size_of_a_line_at_90_deg_has_no_width() {
        let (w, h) = get_perfect_element_size("line", 10.0, 140.0);
        assert!(close(w, 0.0) && close(h, 140.0));
    }

    #[test]
    fn perfect_size_of_an_arrow_at_0_deg_has_no_height() {
        let (w, h) = get_perfect_element_size("arrow", 200.0, 20.0);
        assert!(close(w, 200.0) && close(h, 0.0));
    }

    #[test]
    fn perfect_size_of_an_arrow_at_90_deg_has_no_width() {
        let (w, h) = get_perfect_element_size("arrow", 10.0, 100.0);
        assert!(close(w, 0.0) && close(h, 100.0));
    }

    #[test]
    fn perfect_size_adjusts_height_to_width_times_tan_of_the_locked_angle() {
        let (w, h) = get_perfect_element_size("arrow", 120.0, 185.0);
        assert!(close(w, 120.0) && close(h, 207.846));
    }

    #[test]
    fn perfect_size_at_45_deg_has_equal_sides() {
        let (w, h) = get_perfect_element_size("arrow", 135.0, 145.0);
        assert!(close(w, 135.0) && close(h, 135.0));
    }

    #[test]
    fn perfect_size_of_nothing_is_nothing() {
        let (w, h) = get_perfect_element_size("arrow", 0.0, 0.0);
        assert!(close(w, 0.0) && close(h, 0.0));
    }

    // Our own.

    #[test]
    fn a_shape_square_keeps_the_sign_of_its_height() {
        assert_eq!(
            get_perfect_element_size("rectangle", -30.0, 10.0),
            (-30.0, 30.0)
        );
        assert_eq!(
            get_perfect_element_size("rectangle", 30.0, -10.0),
            (30.0, -30.0)
        );
    }

    fn drag_rectangle(from: Point, to: Point) -> (Vec<Element>, ElementsState, DrawingOutcome) {
        let mut env = DeterministicEnv::new(1);
        let mut elements = Vec::new();
        let mut selection = ElementsState::default();
        let mut session = None;
        let style = ItemStyle::default();
        let hit_test = HitTestContext::default();
        let ctx = DrawingContext {
            style: &style,
            grid_size: None,
            zoom: 1.0,
            tool_locked: false,
            is_touch_screen: false,
            viewport_width: 0.0,
            pen_mode: false,
            hit_test: &hit_test,
            binding_enabled: true,
            is_midpoint_snapping_enabled: true,
        };
        let down = DrawingPointer::mouse(from[0], from[1]);
        drawing_pointer_down(
            &mut elements,
            &mut selection,
            &mut session,
            DrawingTool::Rectangle,
            down,
            &ctx,
            &mut env,
        );
        let to = DrawingPointer::mouse(to[0], to[1]);
        drawing_pointer_move(&mut elements, &mut session, to, &ctx, &mut env);
        let up = drawing_pointer_up(
            &mut elements,
            &mut selection,
            &mut session,
            to,
            &ctx,
            &mut env,
            true,
        );
        assert!(session.is_none());
        (elements, selection, up)
    }

    #[test]
    fn a_rectangle_dragged_up_and_left_is_normalized_and_selected() {
        let (elements, selection, up) = drag_rectangle([100.0, 100.0], [40.0, 70.0]);
        let r = &elements[0];
        assert_eq!((r.x, r.y, r.width, r.height), (40.0, 70.0, 60.0, 30.0));
        assert!(selection.selected_element_ids.contains(&r.id));
        assert_eq!(up.capture, Some(CaptureUpdateAction::Immediately));
        assert!(up.revert_tool);
    }

    #[test]
    fn a_click_with_a_shape_tool_draws_nothing() {
        let (elements, selection, up) = drag_rectangle([100.0, 100.0], [100.0, 100.0]);
        assert!(elements.is_empty());
        assert!(selection.selected_element_ids.is_empty());
        // removed with `updateScene({captureUpdate: NEVER})`
        assert!(up.update_scene_never);
        assert_eq!(up.capture, None);
    }
}
