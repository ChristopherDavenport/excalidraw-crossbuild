//! UniFFI bindings for `excalidraw-crossbuild-core`, consumed from Kotlin, Swift and,
//! built for `wasm32-unknown-unknown`, from TypeScript (see `web/`).
//!
//! Elements cross the boundary as JSON strings in Excalidraw's own format, so
//! the mobile side sees exactly what the web app would, and edits are
//! expressed as JS-style partial updates (`{"x": 10, "strokeColor": "#e03131"}`),
//! like `mutateElement` upstream.
//!
//! Text layout needs real font metrics: the app implements [`TextMeasurer`]
//! with the platform's text APIs (Android `Paint.measureText`, iOS
//! CoreText) using the Excalidraw font files.

// The allocator and panic hook ubrn's wasm player calls; nothing references
// the crate, so without this line the linker drops it.
#[cfg(target_arch = "wasm32")]
extern crate uniffi_runtime_wasm as _;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use excalidraw_crossbuild_fonts::FontMeasurer;

use excalidraw_crossbuild_core::actions::app_selection::get_selection_state_for_elements;
use excalidraw_crossbuild_core::actions::delete::action_delete_selected;
use excalidraw_crossbuild_core::actions::duplicate::action_duplicate_selection;
use excalidraw_crossbuild_core::actions::frame::{
    add_elements_in_new_frame, update_frame_membership_after_drag,
    update_frame_membership_after_resize,
};
use excalidraw_crossbuild_core::actions::group::{action_group, action_ungroup};
use excalidraw_crossbuild_core::actions::history::{action_redo, action_undo, sync_action_result};
use excalidraw_crossbuild_core::actions::insert::{
    insert_new_elements, paste_elements_with_context, PasteOptions,
};
use excalidraw_crossbuild_core::actions::new_element::new_element_from_json;
use excalidraw_crossbuild_core::actions::selection::exclude_elements_in_frames_from_selection;
use excalidraw_crossbuild_core::actions::selection::{
    get_selected_elements, select_groups_for_selected_elements, SelectedElementsOpts,
};
use excalidraw_crossbuild_core::actions::zindex::{
    action_bring_forward, action_bring_to_front, action_send_backward, action_send_to_back,
};
use excalidraw_crossbuild_core::actions::ElementsState;
use excalidraw_crossbuild_core::env::{Env, SystemEnv};
use excalidraw_crossbuild_core::fractional_index::sync_invalid_indices;
use excalidraw_crossbuild_core::geometry::binding::StartOrEnd;
use excalidraw_crossbuild_core::geometry::bounds::get_common_bounds_of;
use excalidraw_crossbuild_core::geometry::drag_elements::drag_selected_elements;
use excalidraw_crossbuild_core::geometry::drag_elements::get_selected_element_ids;
use excalidraw_crossbuild_core::geometry::frame::HitTestContext;
use excalidraw_crossbuild_core::geometry::linear_element_editor::LinearElementEditor;
use excalidraw_crossbuild_core::geometry::transform_handles::EditorInterface;
use excalidraw_crossbuild_core::geometry::type_checks::{
    is_frame_like_element, is_iframe_like_element, ElementsMap,
};
use excalidraw_crossbuild_core::history::types::default_history_app_state;
use excalidraw_crossbuild_core::history::{CaptureUpdateAction, History, Store};
use excalidraw_crossbuild_core::json::stringify;
use excalidraw_crossbuild_core::model::BindMode;
use excalidraw_crossbuild_core::model::Element;
use excalidraw_crossbuild_core::mutate::scene_mutate_element;
use excalidraw_crossbuild_core::obsidian::{
    is_excalidraw_markdown, parse_excalidraw_md, ObsidianDocument,
};
use excalidraw_crossbuild_core::reconcile::{reconcile_elements, LocalInProgress};
use excalidraw_crossbuild_core::render::display_list::{
    build_display_list, build_display_list_cached, DisplayList as CoreDisplayList,
    DisplayListCache, DisplayListConfig,
};
use excalidraw_crossbuild_core::render::export::{export_to_svg_with_font_faces, ExportConfig};
use excalidraw_crossbuild_core::render::static_svg::FrameRendering;
use excalidraw_crossbuild_core::restore::{load_scene, restore_elements, RestoreOptions};
use excalidraw_crossbuild_core::scene::Scene;
use excalidraw_crossbuild_core::skeleton::{
    convert_to_excalidraw_elements as convert_to_excalidraw_elements_core, ConvertOptions,
};
use excalidraw_crossbuild_core::text::measurements::{
    CharWidthCache, TextMeasurer as CoreMeasurer,
};
use excalidraw_crossbuild_core::transform::bound_text::OriginalContainerCache;
use excalidraw_crossbuild_core::transform::{
    bind_arrow_end, bind_text, change_property, commit_text_edit, text_edit_change,
    text_edit_fit_container, transform_elements, unbind_arrow_end, unbind_text, Property,
    PropertyTarget, TransformHandleType, TransformOptions,
};
use serde_json::Value;

uniffi::setup_scaffolding!();

mod app_state;
mod crop;
mod display_list_session;
mod drawing;
mod export;
mod files;
mod lasso;
mod library;
mod line_editor;
mod render;
mod selection;
mod skeleton;

pub use app_state::GridSettings;
pub use display_list_session::{DisplayListDelta, DisplayListSession, KeyedDisplayItem};
pub use drawing::{ActiveTool, PointerUp, Tool};
pub use export::CanvasExport;
pub use files::{BinaryFileData, ImageInsert};
pub use library::{ExcalidrawLibrary, LibraryItemInfo};

pub use render::{
    path_to_svg, ClipRect, DisplayItem, DisplayList, DrawFill, DrawPrimitive, DrawStroke, FillRule,
    FrameClip, ImageCrop, ItemTransform, PathCommand, TextAnchor,
};
pub use selection::{
    Bounds, DoubleTapOutcome, ElementBounds, FormFactor, MultiSelectionBox, PointerAction,
    PointerKind, PointerModifiers, Selection, SelectionBorder, SelectionBorderKind,
    SelectionOverlay, SnapDirection, SnapLineKind, SnapLineRecord, TextEditTarget,
    TransformHandleRect,
};
pub use skeleton::convert_to_excalidraw_elements;

/// Errors carry a `reason` (not `message`, which Kotlin's `Throwable`
/// already has: UniFFI would generate a conflicting declaration).
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ExcalidrawError {
    #[error("not a valid Excalidraw file: {reason}")]
    InvalidFile { reason: String },
    #[error("invalid JSON: {reason}")]
    InvalidJson { reason: String },
    #[error("no element with id {id}")]
    NoSuchElement { id: String },
    #[error("operation failed: {reason}")]
    Failed { reason: String },
}

/// The failure of an app's [`TextMeasurer`]. The app may throw it; any other
/// exception the measurer throws arrives as this too.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum MeasureError {
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for MeasureError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        MeasureError::Failed { reason: e.reason }
    }
}

/// Optionally implemented by the app to replace the bundled fonts: the advance width in CSS px of one line of text
/// (no newlines) in `font`, a CSS font string such as
/// `"20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji"`, as a browser
/// canvas `measureText(text).width` would report it.
///
/// If it throws, the document call that was measuring makes no change: one
/// that can fail throws `ExcalidrawError.Failed`, and one that can't
/// (`moveElements`, `bindText`, `unbindText`, `undo`, `redo`) reports that
/// nothing changed. The document stays usable. Implementations need not
/// declare that they throw.
#[uniffi::export(with_foreign)]
pub trait TextMeasurer: Send + Sync {
    fn line_width(&self, text: String, font: String) -> Result<f64, MeasureError>;
}

/// Optionally implemented by the app to follow the undo/redo state, e.g. to
/// enable its undo and redo buttons. Called after a change to either stack,
/// on the thread that made the change and after the document is unlocked,
/// so the listener may call back into the document.
#[uniffi::export(with_foreign)]
pub trait HistoryListener: Send + Sync {
    fn on_history_changed(&self, can_undo: bool, can_redo: bool);
}

/// When an edit becomes an undo step, as upstream's `CaptureUpdateAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UndoCapture {
    /// An undo step of its own, together with any `Eventually` changes
    /// before it.
    Immediately,
    /// Joins the next `Immediately` change (one step for a whole gesture).
    Eventually,
    /// Never undoable, e.g. changes from a collaborator.
    Never,
}

impl From<UndoCapture> for CaptureUpdateAction {
    fn from(c: UndoCapture) -> Self {
        match c {
            UndoCapture::Immediately => CaptureUpdateAction::Immediately,
            UndoCapture::Eventually => CaptureUpdateAction::Eventually,
            UndoCapture::Never => CaptureUpdateAction::Never,
        }
    }
}

/// The process-wide measurer over the bundled Excalidraw fonts, shared by
/// every document (and by [`register_font`]). It measures as desktop
/// Chrome does, so text lays out the same on Android, iOS and the web app.
fn bundled_measurer() -> &'static FontMeasurer {
    static MEASURER: OnceLock<FontMeasurer> = OnceLock::new();
    MEASURER.get_or_init(FontMeasurer::new)
}

/// Make a font available to text measurement, as an `@font-face` would:
/// a custom font under its CSS family name, or a Xiaolai (CJK) subset the
/// app downloaded. `data` is TrueType/OpenType (not WOFF2);
/// `unicode_range` is the CSS descriptor (`"U+0-ff,U+131"`), or `None` for
/// all of Unicode. Applies to every document using the bundled fonts.
#[uniffi::export]
pub fn register_font(
    css_family: String,
    data: Vec<u8>,
    unicode_range: Option<String>,
) -> Result<(), ExcalidrawError> {
    bundled_measurer()
        .register_font(&css_family, data, unicode_range.as_deref())
        .map_err(failed)
}

/// The text measurer a document uses: the bundled fonts, or the app's own.
enum Measurer {
    Bundled(&'static FontMeasurer),
    /// The app's measurer, with upstream's per-character cache.
    Foreign {
        inner: Arc<dyn TextMeasurer>,
        cache: CharWidthCache,
    },
}

impl Measurer {
    fn new(custom: Option<Arc<dyn TextMeasurer>>) -> Self {
        match custom {
            None => Measurer::Bundled(bundled_measurer()),
            Some(inner) => Measurer::Foreign {
                inner,
                cache: CharWidthCache::new(),
            },
        }
    }
}

thread_local! {
    /// The first failure of an app's measurer during the current document
    /// call on this thread (callbacks run on the calling thread).
    static MEASURE_FAILURE: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

impl Measurer {
    /// Start a call that may measure: forget a failure left by a call that
    /// never checked.
    fn begin(&self) {
        MEASURE_FAILURE.with(|f| f.borrow_mut().take());
    }

    /// End a call that may have measured: the app's measurer failed during
    /// it. The character widths cached during the call came partly from the
    /// fallback, so the cache is cleared.
    fn take_failure(&self) -> Option<String> {
        let failure = MEASURE_FAILURE.with(|f| f.borrow_mut().take())?;
        if let Measurer::Foreign { cache, .. } = self {
            cache.clear();
        }
        Some(failure)
    }

    /// [`Measurer::take_failure`] as the call's error.
    fn check(&self) -> Result<(), ExcalidrawError> {
        match self.take_failure() {
            Some(reason) => Err(measure_failed(reason)),
            None => Ok(()),
        }
    }

    /// Run `f`, a call with nothing to roll back, failing if the app's
    /// measurer failed.
    fn run<T>(&self, f: impl FnOnce() -> Result<T, ExcalidrawError>) -> Result<T, ExcalidrawError> {
        self.begin();
        let result = f();
        self.check()?;
        result
    }
}

fn measure_failed(reason: String) -> ExcalidrawError {
    ExcalidrawError::Failed {
        reason: format!("the text measurer failed: {reason}"),
    }
}

impl CoreMeasurer for Measurer {
    /// The app's measurer, until it fails. Then the call finishes with the
    /// bundled fonts' widths (without asking the app again) and its result
    /// is discarded; see [`EditGuard::check_measure`]. A Rust panic can't
    /// unwind on `wasm32-unknown-unknown`, so the core's infallible
    /// measurer can't abort the call itself.
    fn line_width(&self, text: &str, font: &str) -> f64 {
        match self {
            Measurer::Bundled(m) => m.line_width(text, font),
            Measurer::Foreign { inner, .. } => {
                if MEASURE_FAILURE.with(|f| f.borrow().is_some()) {
                    return bundled_measurer().line_width(text, font);
                }
                match inner.line_width(text.to_owned(), font.to_owned()) {
                    Ok(width) => width,
                    Err(MeasureError::Failed { reason }) => {
                        MEASURE_FAILURE.with(|f| *f.borrow_mut() = Some(reason));
                        bundled_measurer().line_width(text, font)
                    }
                }
            }
        }
    }

    fn char_width_cache(&self) -> Option<&CharWidthCache> {
        match self {
            Measurer::Bundled(m) => m.char_width_cache(),
            Measurer::Foreign { cache, .. } => Some(cache),
        }
    }
}

/// Z-order changes, as the web app's arrange menu.
#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum ZOrder {
    SendBackward,
    BringForward,
    SendToBack,
    BringToFront,
}

fn failed(e: impl std::fmt::Display) -> ExcalidrawError {
    ExcalidrawError::Failed {
        reason: e.to_string(),
    }
}

/// Upstream actions read the selection from appState; selecting elements
/// also selects their groups (`selectGroupsForSelectedElements`).
fn selection(ids: &[String], elements: &[Element]) -> ElementsState {
    select_groups_for_selected_elements(
        &ElementsState::with_selected(ids.iter().cloned()),
        elements,
    )
}

/// The state an action reads: `ids` as if they were selected, or the
/// document's selection.
fn action_state(
    ids: Option<&[String]>,
    current: &ElementsState,
    elements: &[Element],
) -> ElementsState {
    match ids {
        Some(ids) => selection(ids, elements),
        None => current.clone(),
    }
}

/// `getSelectionStateForElements(targets, nonDeletedElements, appState)`
/// for the elements with the given ids, as actions select their results;
/// paste first drops children of pasted frames
/// (`excludeElementsInFramesFromSelection`).
fn selection_of(
    ids: &[String],
    elements: &[Element],
    state: &ElementsState,
    exclude_in_frames: bool,
) -> ElementsState {
    let non_deleted: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
    let targets: Vec<&Element> = non_deleted.iter().filter(|e| ids.contains(&e.id)).collect();
    let targets = if exclude_in_frames {
        exclude_elements_in_frames_from_selection(&targets)
    } else {
        targets
    };
    get_selection_state_for_elements(&targets, &non_deleted, state, false)
}

/// Which end of an arrow.
#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum ArrowEnd {
    Start,
    End,
}

impl From<ArrowEnd> for StartOrEnd {
    fn from(e: ArrowEnd) -> Self {
        match e {
            ArrowEnd::Start => StartOrEnd::Start,
            ArrowEnd::End => StartOrEnd::End,
        }
    }
}

/// How an arrow end attaches to a shape: `Orbit` stops at the outline (the
/// usual case), `Inside` pins the end to a point inside the shape.
#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum ArrowBindMode {
    Orbit,
    Inside,
}

/// Modifier keys of a resize/rotate gesture.
#[derive(Debug, Clone, Copy, Default, uniffi::Record)]
pub struct TransformModifiers {
    /// Keep the aspect ratio (Shift on desktop).
    pub keep_aspect_ratio: bool,
    /// Resize about the center (Alt on desktop).
    pub from_center: bool,
    /// Snap rotation to 15° steps (Shift on desktop).
    pub snap_angle: bool,
}

/// State captured when a resize/rotate gesture starts, as upstream keeps the
/// pointer-down copies of the elements.
#[derive(Clone)]
struct Gesture {
    ids: Vec<String>,
    originals: Vec<Element>,
    center: [f64; 2],
}

impl Gesture {
    /// The pointer-down state of a transform of `ids`: the elements as they
    /// are, and the center of the selection's bounds.
    fn new(elements: &[Element], ids: &[String]) -> Self {
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let selected = get_selected_element_ids(elements, &refs);
        let originals: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
        let map = ElementsMap::non_deleted(elements);
        let [x1, y1, x2, y2] =
            get_common_bounds_of(selected.iter().filter_map(|id| map.get(id)), map);
        Self {
            ids: selected,
            originals,
            center: [(x1 + x2) / 2.0, (y1 + y2) / 2.0],
        }
    }
}

struct Inner {
    scene: Scene,
    env: Box<dyn Env + Send>,
    container_cache: OriginalContainerCache,
    gesture: Option<Gesture>,
    /// The selection tool's gesture between `pointer_down` and `pointer_up`.
    pointer: Option<selection::PointerGesture>,
    /// The lasso being drawn (`lassoTrail`), from `pointer_down` to
    /// `pointer_up`.
    lasso: Option<lasso::LassoGesture>,
    /// `appState.zoom.value`: hit tolerances and handle sizes depend on it.
    zoom: f64,
    /// The device, for transform handles and hit tests.
    editor_interface: EditorInterface,
    /// The Obsidian `.excalidraw.md` file the scene was opened from, kept to
    /// write it back with its notes and frontmatter.
    obsidian: Option<ObsidianDocument>,
    /// Captures changes for undo/redo and sync, as the editor's store does.
    store: Store,
    history: History,
    /// The selection (`selectedElementIds`, `selectedGroupIds`,
    /// `editingGroupId` of upstream's appState).
    selection: ElementsState,
    /// The editor state history sees (`HistoryAppState`). `name` and
    /// `viewBackgroundColor` mirror the scene's appState, the selection
    /// keys and `selectedLinearElement` mirror [`Inner::selection`] (or,
    /// while drawing, the drawing's line editor).
    ///
    /// DEVIATION: `croppingElementId`, `activeLockedId` and
    /// `lockedMultiSelections` are not modeled and stay at their defaults.
    history_app_state: serde_json::Map<String, Value>,
    history_listener: Option<Arc<dyn HistoryListener>>,
    /// `appState.activeTool.type` and `.locked`.
    active_tool: drawing::Tool,
    tool_locked: bool,
    /// The element being drawn (`newElement`, `multiElement`) and its
    /// gesture.
    drawing: Option<excalidraw_crossbuild_core::actions::drawing_tool::DrawingSession>,
    /// The `currentItem*` style new elements get.
    item_style: excalidraw_crossbuild_core::actions::drawing_tool::ItemStyle,
    /// `appState.width` in CSS pixels (the tap line's length).
    viewport_width: f64,
    /// `appState.height` in CSS pixels (inserted images' size).
    viewport_height: f64,
    /// `editorInterface.isTouchScreen`.
    is_touch_screen: bool,
    /// `appState.penMode`, `appState.penDetected`.
    pen_mode: bool,
    pen_detected: bool,
    /// `appState.bindingPreference`: arrows bind to shapes as they are
    /// drawn (Ctrl flips it for one event).
    binding_preference: bool,
    /// `appState.isMidpointSnappingEnabled`.
    midpoint_snapping: bool,
    /// `appState.suggestedBinding` while the line editor drags an arrow's
    /// end (the drawing session keeps its own).
    suggested_binding:
        Option<excalidraw_crossbuild_core::geometry::linear_element_editor::SuggestedBinding>,
    /// The last pointer move, with or without a button
    /// (`lastPointerMoveCoords`), where `cursor.refreshHover()` hovers
    /// again after a pointer up.
    last_move: Option<[f64; 2]>,
    /// Each element's display-list fragment, per theme (`[light, dark]`), so
    /// a redraw regenerates only the elements that changed. See
    /// [`DisplayListCache`].
    display_list_cache: [DisplayListCache; 2],
    /// Object snapping of a selection drag: `SnapCache` (filled on the
    /// drag's first move, cleared on pointer up), `appState.snapLines` and
    /// `appState.selectedElementsAreBeingDragged`.
    snap: selection::DragSnap,
    /// The crop editor (`croppingElementId`, `isCropping`).
    crop: crop::CropState,
}

impl Inner {
    /// The end of `App.addElementsFromPasteOrLibrary`: the inserted
    /// elements become the selection (frames' children excepted), then
    /// `setActiveTool({type: preferredSelectionTool.type}, {keepSelection:
    /// true})`, which also ends any gesture or drawing session.
    pub(crate) fn finish_insert(&mut self, new_ids: &[String]) {
        self.selection = selection_of(new_ids, &self.scene.elements, &self.selection, true);
        self.gesture = None;
        self.pointer = None;
        self.drawing = None;
        self.active_tool = crate::drawing::Tool::Selection;
    }

    fn new(scene: Scene, env: Box<dyn Env + Send>, obsidian: Option<ObsidianDocument>) -> Self {
        let mut inner = Self {
            scene,
            env,
            container_cache: OriginalContainerCache::default(),
            gesture: None,
            pointer: None,
            lasso: None,
            zoom: 1.0,
            editor_interface: FormFactor::default().into(),
            obsidian,
            store: Store::new(),
            history: History::new(),
            selection: ElementsState::default(),
            history_app_state: default_history_app_state(),
            history_listener: None,
            active_tool: drawing::Tool::default(),
            tool_locked: false,
            drawing: None,
            item_style: Default::default(),
            viewport_width: f64::INFINITY,
            viewport_height: f64::INFINITY,
            is_touch_screen: FormFactor::default() != FormFactor::Desktop,
            pen_mode: false,
            pen_detected: false,
            binding_preference: true,
            midpoint_snapping: true,
            suggested_binding: None,
            display_list_cache: Default::default(),
            last_move: None,
            snap: Default::default(),
            crop: Default::default(),
        };
        // loading a scene is never undoable
        inner.commit(Some(CaptureUpdateAction::Never));
        inner
    }

    /// `name` and `viewBackgroundColor` of the scene and the selection, into
    /// the history app state.
    fn sync_history_app_state(&mut self) {
        let selection = &self.selection;
        let selected_element_ids: serde_json::Map<String, Value> = selection
            .selected_element_ids
            .iter()
            .map(|id| (id.clone(), Value::Bool(true)))
            .collect();
        let selected_group_ids: serde_json::Map<String, Value> = selection
            .selected_group_ids
            .iter()
            .map(|(id, &selected)| (id.clone(), Value::Bool(selected)))
            .collect();
        let editing_group_id = selection
            .editing_group_id
            .clone()
            .map_or(Value::Null, Value::String);
        self.history_app_state.insert(
            "selectedElementIds".into(),
            Value::Object(selected_element_ids),
        );
        self.history_app_state
            .insert("selectedGroupIds".into(), Value::Object(selected_group_ids));
        self.history_app_state
            .insert("editingGroupId".into(), editing_group_id);
        let editor = match &self.drawing {
            Some(session) => session.linear_editor(),
            None => selection.selected_linear_element.as_ref(),
        };
        let selected_linear_element = match editor {
            Some(l) => serde_json::json!({"elementId": l.element_id, "isEditing": l.is_editing}),
            None => Value::Null,
        };
        self.history_app_state
            .insert("selectedLinearElement".into(), selected_linear_element);
        let app_state = &self.scene.app_state;
        let name = app_state.get("name").cloned().unwrap_or(Value::Null);
        let background = app_state
            .get("viewBackgroundColor")
            .cloned()
            .unwrap_or_else(|| Value::String("#ffffff".into()));
        self.history_app_state.insert("name".into(), name);
        self.history_app_state
            .insert("viewBackgroundColor".into(), background);
    }

    /// `store.commit(elements, appState)`, after scheduling `action`.
    fn commit(&mut self, action: Option<CaptureUpdateAction>) {
        if let Some(action) = action {
            self.store.schedule_action(action);
        }
        self.sync_history_app_state();
        self.store.commit(
            Some(&self.scene.elements),
            Some(&self.history_app_state),
            Some(&mut self.history),
            self.env.as_mut(),
        );
        // `componentDidUpdate`: the selection may only hold elements that
        // are in the scene and not deleted
        excalidraw_crossbuild_core::actions::app_selection::drop_deleted(
            &mut self.selection,
            &self.scene.elements,
        );
    }

    /// The selected elements' ids (non-deleted, in z-order).
    fn selected_ids(&self) -> Vec<String> {
        get_selected_elements(
            &self.scene.elements,
            &self.selection.selected_element_ids,
            SelectedElementsOpts::default(),
        )
        .into_iter()
        .map(|i| self.scene.elements[i].id.clone())
        .collect()
    }

    /// The end of a resize/rotate gesture: the transformed elements join or
    /// leave frames by their new geometry.
    fn end_transform(&mut self) -> Result<(), ExcalidrawError> {
        let Some(g) = self.gesture.take() else {
            return Ok(());
        };
        let state = select_groups_for_selected_elements(
            &ElementsState::with_selected(g.ids),
            &self.scene.elements,
        );
        update_frame_membership_after_resize(&mut self.scene.elements, &state, self.env.as_mut())
            .map_err(|e| failed(e.to_string()))
    }

    /// An undo or redo: `actionUndo`/`actionRedo`, `syncActionResult`.
    fn perform_history(&mut self, undo: bool, measurer: &Measurer) -> bool {
        self.sync_history_app_state();
        let in_gesture = self.gesture.is_some() || self.pointer.is_some() || self.drawing.is_some();
        let result = if undo {
            action_undo(
                &mut self.history,
                &mut self.store,
                &self.scene.elements,
                &self.history_app_state,
                in_gesture,
                measurer,
                self.env.as_mut(),
            )
        } else {
            action_redo(
                &mut self.history,
                &mut self.store,
                &self.scene.elements,
                &self.history_app_state,
                in_gesture,
                measurer,
                self.env.as_mut(),
            )
        };
        let changed = sync_action_result(
            result,
            &mut self.store,
            &mut self.scene.elements,
            &mut self.history_app_state,
            self.env.as_mut(),
        );
        // the selection follows the restored one
        let app_state = &self.history_app_state;
        let object_keys = |key: &str| -> Vec<(String, bool)> {
            match app_state.get(key) {
                Some(Value::Object(o)) => o
                    .iter()
                    .map(|(k, v)| (k.clone(), v.as_bool().unwrap_or(false)))
                    .collect(),
                _ => Vec::new(),
            }
        };
        self.selection = ElementsState {
            // `selectedElementIds` holds `true` entries only
            selected_element_ids: object_keys("selectedElementIds")
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
            selected_group_ids: object_keys("selectedGroupIds").into_iter().collect(),
            editing_group_id: app_state
                .get("editingGroupId")
                .and_then(Value::as_str)
                .map(str::to_owned),
            selected_linear_element: None,
        };
        self.selection.selected_linear_element =
            app_state.get("selectedLinearElement").and_then(|l| {
                let id = l.get("elementId")?.as_str()?;
                let is_editing = l.get("isEditing").and_then(Value::as_bool) == Some(true);
                let element = self.scene.elements.iter().find(|e| e.id == id)?;
                Some(LinearElementEditor::new(element, is_editing))
            });
        // the scene's appState follows the restored name and background
        for key in ["name", "viewBackgroundColor"] {
            match self.history_app_state.get(key) {
                Some(Value::Null) | None => {
                    self.scene.app_state.remove(key);
                }
                Some(value) => {
                    self.scene.app_state.insert(key.into(), value.clone());
                }
            }
        }
        changed
    }
}

/// What a call that measures text can change, copied before it runs so the
/// call can be undone when the app's measurer fails. The environment (ids,
/// seeds) and the display-list cache (keyed by content) aren't restored.
struct Rollback {
    scene: Scene,
    container_cache: OriginalContainerCache,
    gesture: Option<Gesture>,
    pointer: Option<selection::PointerGesture>,
    selection: ElementsState,
    history_app_state: serde_json::Map<String, Value>,
    active_tool: drawing::Tool,
    drawing: Option<excalidraw_crossbuild_core::actions::drawing_tool::DrawingSession>,
    suggested_binding:
        Option<excalidraw_crossbuild_core::geometry::linear_element_editor::SuggestedBinding>,
    last_move: Option<[f64; 2]>,
    /// Undo and redo change the store and history before they can fail;
    /// other calls change them only when the guard commits.
    store_and_history: Option<(Store, History)>,
}

impl Rollback {
    fn take(inner: &Inner, with_history: bool) -> Self {
        Self {
            scene: inner.scene.clone(),
            container_cache: inner.container_cache.clone(),
            gesture: inner.gesture.clone(),
            pointer: inner.pointer.clone(),
            selection: inner.selection.clone(),
            history_app_state: inner.history_app_state.clone(),
            active_tool: inner.active_tool,
            drawing: inner.drawing.clone(),
            suggested_binding: inner.suggested_binding.clone(),
            last_move: inner.last_move,
            store_and_history: with_history.then(|| (inner.store.clone(), inner.history.clone())),
        }
    }

    fn restore(self, inner: &mut Inner) {
        inner.scene = self.scene;
        inner.container_cache = self.container_cache;
        inner.gesture = self.gesture;
        inner.pointer = self.pointer;
        inner.selection = self.selection;
        inner.history_app_state = self.history_app_state;
        inner.active_tool = self.active_tool;
        inner.drawing = self.drawing;
        inner.suggested_binding = self.suggested_binding;
        inner.last_move = self.last_move;
        if let Some((store, history)) = self.store_and_history {
            inner.store = store;
            inner.history = history;
        }
    }
}

/// When an edit is captured: see [`ExcalidrawDocument::edit`].
#[derive(Clone, Copy)]
enum Capture {
    Now(CaptureUpdateAction),
    /// `EVENTUALLY` during a resize/rotate gesture, else `IMMEDIATELY`.
    GestureAware,
}

/// The document locked for an edit. When it goes out of scope the edit is
/// committed to the store (as the editor commits after each update), the
/// lock is released, and then the history listener is told if the undo or
/// redo stacks changed.
///
/// A guard from [`ExcalidrawDocument::edit_measuring`] also undoes the edit,
/// and commits nothing, when the app's measurer failed during it (see
/// [`EditGuard::check_measure`]).
struct EditGuard<'a> {
    guard: Option<MutexGuard<'a, Inner>>,
    capture: Option<Capture>,
    /// The measurer, for a call that may measure.
    measurer: Option<&'a Measurer>,
    /// The state before the call, when the measurer can fail.
    rollback: Option<Box<Rollback>>,
}

impl<'a> EditGuard<'a> {
    /// From here on the call may measure text with `measurer`: copy the
    /// state to undo the call when the measurer fails, unless it's the
    /// bundled one (which can't).
    fn measure(&mut self, measurer: &'a Measurer) {
        measurer.begin();
        self.measurer = Some(measurer);
        if matches!(measurer, Measurer::Foreign { .. }) {
            let inner = self.guard.as_ref().expect("held until drop");
            self.rollback = Some(Box::new(Rollback::take(inner, self.capture.is_none())));
        }
    }

    /// Ends a call that may have measured text. When the app's measurer
    /// failed, the call's changes are undone, nothing is committed, and the
    /// call fails.
    fn check_measure(&mut self) -> Result<(), ExcalidrawError> {
        let Some(reason) = self.measurer.and_then(Measurer::take_failure) else {
            return Ok(());
        };
        self.capture = None;
        if let Some(rollback) = self.rollback.take() {
            let inner = self.guard.as_mut().expect("held until drop");
            rollback.restore(inner);
        }
        Err(measure_failed(reason))
    }
}

impl std::ops::Deref for EditGuard<'_> {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        self.guard.as_ref().expect("held until drop")
    }
}

impl std::ops::DerefMut for EditGuard<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        self.guard.as_mut().expect("held until drop")
    }
}

impl Drop for EditGuard<'_> {
    fn drop(&mut self) {
        if self.guard.is_none() || std::thread::panicking() {
            return;
        }
        // a call that returned without checking still drops its changes
        let _ = self.check_measure();
        let Some(mut inner) = self.guard.take() else {
            return;
        };
        if let Some(capture) = self.capture {
            let action = match capture {
                Capture::Now(action) => action,
                Capture::GestureAware if inner.gesture.is_some() => CaptureUpdateAction::Eventually,
                Capture::GestureAware => CaptureUpdateAction::Immediately,
            };
            inner.commit(Some(action));
        }
        let changed = !inner.history.take_events().is_empty();
        let listener = inner.history_listener.clone();
        let (can_undo, can_redo) = (
            !inner.history.is_undo_stack_empty(),
            !inner.history.is_redo_stack_empty(),
        );
        drop(inner);
        if let (true, Some(listener)) = (changed, listener) {
            listener.on_history_changed(can_undo, can_redo);
        }
    }
}

/// An open Excalidraw scene. All methods are thread-safe.
#[derive(uniffi::Object)]
pub struct ExcalidrawDocument {
    inner: Mutex<Inner>,
    measurer: Measurer,
}

fn parse_object(text: &str) -> Result<serde_json::Map<String, Value>, ExcalidrawError> {
    match serde_json::from_str(text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(ExcalidrawError::InvalidJson {
            reason: "expected a JSON object".into(),
        }),
        Err(e) => Err(ExcalidrawError::InvalidJson {
            reason: e.to_string(),
        }),
    }
}

fn parse_array(text: &str) -> Result<Vec<Value>, ExcalidrawError> {
    match serde_json::from_str(text) {
        Ok(Value::Array(a)) => Ok(a),
        Ok(_) => Err(ExcalidrawError::InvalidJson {
            reason: "expected a JSON array".into(),
        }),
        Err(e) => Err(ExcalidrawError::InvalidJson {
            reason: e.to_string(),
        }),
    }
}

impl ExcalidrawDocument {
    /// The document's state. A panic during an earlier call poisons the
    /// mutex; the document stays usable, with whatever that call had changed
    /// before it failed, as an exception in the web editor would leave it.
    /// (A failing `TextMeasurer` doesn't panic: see [`EditGuard`].)
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with_scene(scene: Scene, env: Box<dyn Env + Send>, measurer: Measurer) -> Self {
        Self {
            inner: Mutex::new(Inner::new(scene, env, None)),
            measurer,
        }
    }

    /// Lock the document for an edit captured as `capture` (see
    /// [`EditGuard`]).
    fn edit(&self, capture: Capture) -> EditGuard<'_> {
        EditGuard {
            guard: Some(self.lock()),
            capture: Some(capture),
            measurer: None,
            rollback: None,
        }
    }

    /// [`ExcalidrawDocument::edit`] for a call that measures text: when the
    /// app's measurer fails, the edit is undone (see
    /// [`EditGuard::check_measure`]). Copies the state first, so only with
    /// an app's measurer (the bundled one can't fail).
    fn edit_measuring(&self, capture: Capture) -> EditGuard<'_> {
        self.measuring_guard(Some(capture))
    }

    /// Lock the document for a history operation: no capture of its own,
    /// but the listener is told about stack changes.
    fn edit_history(&self) -> EditGuard<'_> {
        EditGuard {
            guard: Some(self.lock()),
            capture: None,
            measurer: None,
            rollback: None,
        }
    }

    /// Run `f` as an edit captured as `capture` that measures text: when the
    /// app's measurer failed during it, its changes are undone and it fails.
    fn edit_measured<T>(
        &self,
        capture: Capture,
        f: impl FnOnce(&mut Inner) -> Result<T, ExcalidrawError>,
    ) -> Result<T, ExcalidrawError> {
        let mut guard = self.edit_measuring(capture);
        let result = f(&mut guard);
        guard.check_measure()?;
        result
    }

    /// `undo` or `redo`: a history operation that measures text, undone
    /// (store and history included) if the app's measurer fails.
    fn perform_history(&self, undo: bool) -> bool {
        let mut guard = self.measuring_guard(None);
        let changed = guard.perform_history(undo, &self.measurer);
        if guard.check_measure().is_err() {
            return false;
        }
        guard.commit(None);
        changed
    }

    fn measuring_guard(&self, capture: Option<Capture>) -> EditGuard<'_> {
        let mut guard = EditGuard {
            guard: Some(self.lock()),
            capture,
            measurer: None,
            rollback: None,
        };
        guard.measure(&self.measurer);
        guard
    }
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// An empty scene. Text is measured with the bundled Excalidraw fonts
    /// unless `measurer` is given.
    #[uniffi::constructor(default(measurer = None))]
    pub fn new_empty(measurer: Option<Arc<dyn TextMeasurer>>) -> Self {
        // a new editor's app state, as `getDefaultAppState` gives it
        let scene = Scene {
            app_state: excalidraw_crossbuild_core::restore::restore_app_state(&Default::default()),
            ..Scene::default()
        };
        Self::with_scene(
            scene,
            Box::new(SystemEnv::default()),
            Measurer::new(measurer),
        )
    }

    /// Open a `.excalidraw` (JSON), `.excalidraw.png` or `.excalidraw.svg`
    /// file and normalize it exactly as excalidraw.com does when loading a
    /// file (`restoreElements` with binding repair, `restoreAppState`).
    /// Also opens Obsidian `.excalidraw.md` files. Text is measured with
    /// the bundled Excalidraw fonts unless `measurer` is given.
    #[uniffi::constructor(default(measurer = None))]
    pub fn open(
        bytes: Vec<u8>,
        measurer: Option<Arc<dyn TextMeasurer>>,
    ) -> Result<Self, ExcalidrawError> {
        let mut env: Box<dyn Env + Send> = Box::new(SystemEnv::default());
        let fm = Measurer::new(measurer);
        let scene = fm.run(|| {
            load_scene(&bytes, None, RestoreOptions::default(), &fm, env.as_mut()).map_err(|e| {
                ExcalidrawError::InvalidFile {
                    reason: e.to_string(),
                }
            })
        })?;
        let obsidian = std::str::from_utf8(&bytes)
            .ok()
            .filter(|text| is_excalidraw_markdown(text))
            .and_then(|text| parse_excalidraw_md(text).ok());
        Ok(Self {
            inner: Mutex::new(Inner::new(scene, env, obsidian)),
            measurer: fm,
        })
    }

    /// Whether the scene was opened from an Obsidian `.excalidraw.md` file.
    pub fn is_obsidian(&self) -> bool {
        self.lock().obsidian.is_some()
    }

    /// Serialize as an Obsidian `.excalidraw.md` file. A file opened from
    /// one keeps its frontmatter, notes and unchanged sections byte for
    /// byte; otherwise a new file in the plugin's default layout is made.
    /// `compress` picks the plugin's `compressed-json` drawing block; `None`
    /// keeps the opened file's choice (uncompressed for a new file).
    #[uniffi::method(default(compress = None))]
    pub fn to_obsidian_markdown(&self, compress: Option<bool>) -> String {
        let inner = self.lock();
        let fresh;
        let doc = match &inner.obsidian {
            Some(doc) => doc,
            None => {
                fresh = ObsidianDocument::new();
                &fresh
            }
        };
        doc.to_markdown(&inner.scene, compress.unwrap_or(doc.is_compressed()))
    }

    /// Serialize as a `.excalidraw` file. Keep deleted elements when the
    /// result will be merged with another copy of the scene.
    pub fn to_json(&self, include_deleted: bool) -> String {
        self.lock().scene.to_json_string(include_deleted)
    }

    /// Ids of all elements in z-order (deleted ones included).
    pub fn element_ids(&self) -> Vec<String> {
        self.lock()
            .scene
            .elements
            .iter()
            .map(|e| e.id.clone())
            .collect()
    }

    /// All elements as a JSON array, in z-order.
    pub fn elements_json(&self, include_deleted: bool) -> String {
        let inner = self.lock();
        let v: Vec<Value> = inner
            .scene
            .elements
            .iter()
            .filter(|e| include_deleted || !e.is_deleted)
            .map(Element::to_json)
            .collect();
        stringify(&Value::Array(v), 0)
    }

    /// One element as Excalidraw JSON.
    pub fn element_json(&self, id: String) -> Option<String> {
        let inner = self.lock();
        inner.scene.get(&id).map(|e| stringify(&e.to_json(), 0))
    }

    /// Low-level: apply a partial update exactly like upstream's
    /// `scene.mutateElement`, without derived updates (bound text, arrows).
    /// Elbow arrows are re-routed when `points` or `fixedSegments` change. Returns
    /// whether anything changed. Prefer the specific operations for edits a
    /// user makes.
    ///
    /// `capture` says when the update becomes an undo step; by default it
    /// joins the next `Immediately` edit, as part of a gesture would.
    #[uniffi::method(default(capture = None))]
    pub fn update_element(
        &self,
        id: String,
        updates_json: String,
        capture: Option<UndoCapture>,
    ) -> Result<bool, ExcalidrawError> {
        let updates = parse_object(&updates_json)?;
        let capture = capture.unwrap_or(UndoCapture::Eventually).into();
        let mut guard = self.edit(Capture::Now(capture));
        let Inner { scene, env, .. } = &mut *guard;
        let index = scene
            .elements
            .iter()
            .position(|e| e.id == id)
            .ok_or(ExcalidrawError::NoSuchElement { id: id.clone() })?;
        scene_mutate_element(&mut scene.elements, index, env.as_mut(), &updates).map_err(|e| {
            ExcalidrawError::InvalidJson {
                reason: e.to_string(),
            }
        })
    }

    /// Move elements by (dx, dy) the way dragging a selection does on the
    /// web: bound text follows, bound arrows are updated, arrows dragged
    /// without their targets are unbound, frames move their children.
    pub fn move_elements(&self, ids: Vec<String>, dx: f64, dy: f64) {
        // a failed measurer leaves the elements unmoved
        let _ = self.edit_measured(Capture::Now(CaptureUpdateAction::Eventually), |inner| {
            let Inner { scene, env, .. } = inner;
            let original: Vec<Element> = scene
                .elements
                .iter()
                .filter(|e| !e.is_deleted)
                .cloned()
                .collect();
            drag_selected_elements(
                &mut scene.elements,
                &original,
                &ids,
                [dx, dy],
                [0.0, 0.0],
                None,
                &self.measurer,
                env.as_mut(),
            );
            Ok(())
        });
    }

    /// Finish a drag of `ids` released at scene point (x, y), as the web
    /// editor does on pointer up: the elements join the frame they were
    /// dropped in, or leave theirs once they no longer overlap it. Call it
    /// once after the [`Self::move_elements`] calls of one drag. Returns the
    /// frame they were dropped into, if any.
    pub fn drop_elements(
        &self,
        ids: Vec<String>,
        x: f64,
        y: f64,
    ) -> Result<Option<String>, ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        let Inner { scene, env, .. } = &mut *guard;
        let state = select_groups_for_selected_elements(
            &ElementsState::with_selected(ids),
            &scene.elements,
        );
        let ctx = HitTestContext {
            selected_element_ids: state.selected_element_ids.clone(),
            is_mobile_device: true,
            ..HitTestContext::default()
        };
        let dropped = update_frame_membership_after_drag(
            &mut scene.elements,
            &state,
            [x, y],
            &ctx,
            env.as_mut(),
        )
        .map_err(|e| failed(e.to_string()))?;
        Ok(dropped.target_frame_id)
    }

    /// Merge another copy of this scene (e.g. from a sync service or a
    /// collaborator), as `reconcileElements` does in collaboration. Remote
    /// elements are restored first, as upstream's collab client does.
    pub fn reconcile(&self, remote_elements_json: String) -> Result<(), ExcalidrawError> {
        let raw = parse_array(&remote_elements_json)?;
        // `updateScene({elements, captureUpdate: NEVER})`, then the commit:
        // remote changes are never undoable, and entries whose elements a
        // peer deleted are skipped by undo
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let Inner {
            scene,
            env,
            store,
            history_app_state,
            ..
        } = &mut *guard;
        // only restoring measures, before anything changes
        let remote = self.measurer.run(|| {
            Ok(restore_elements(
                &raw,
                None,
                RestoreOptions::none(),
                &self.measurer,
                env.as_mut(),
            ))
        })?;
        let local = std::mem::take(&mut scene.elements);
        match reconcile_elements(
            local.clone(),
            remote,
            &LocalInProgress::default(),
            env.as_mut(),
        ) {
            Ok(mut merged) => {
                store.schedule_micro_action(
                    CaptureUpdateAction::Never,
                    &local,
                    history_app_state,
                    Some(&merged),
                    None,
                    env.as_mut(),
                );
                // `scene.replaceAllElements`; on failure the order stands
                let _ = sync_invalid_indices(&mut merged, env.as_mut());
                scene.elements = merged;
                Ok(())
            }
            Err(e) => {
                scene.elements = local;
                Err(ExcalidrawError::Failed {
                    reason: e.to_string(),
                })
            }
        }
    }

    /// Create an element like the web app's tools do (`newElement`,
    /// `newTextElement`, `newArrowElement`, ...) from JS-style options, e.g.
    /// `create_element("rectangle", {"x":0,"y":0,"width":100,"height":50})`,
    /// and add it on top. As after drawing it with a tool, it becomes the
    /// selection (a freedraw stroke leaves nothing selected). A new frame
    /// adopts the elements wholly inside it, as drawing one with the frame
    /// tool does (`handleCanvasPointerUp`). Returns the new element's id.
    ///
    /// `capture` says when the creation becomes an undo step: by default
    /// its own. With `Eventually` it joins the next `Immediately` edit, as
    /// upstream's text editing does: a new text, then its `setText` or
    /// `bindText`, is one step.
    #[uniffi::method(default(capture = None))]
    pub fn create_element(
        &self,
        element_type: String,
        opts_json: String,
        capture: Option<UndoCapture>,
    ) -> Result<String, ExcalidrawError> {
        let opts = parse_object(&opts_json)?;
        let capture = capture.unwrap_or(UndoCapture::Immediately).into();
        let mut guard = self.edit(Capture::Now(capture));
        let Inner {
            scene,
            env,
            selection: current,
            ..
        } = &mut *guard;
        // only creating the element measures, before anything changes
        let el = self.measurer.run(|| {
            new_element_from_json(&element_type, &opts, &self.measurer, env.as_mut())
                .map_err(failed)
        })?;
        let id = el.id.clone();
        let is_freedraw = element_type == "freedraw";
        let is_frame_like = is_frame_like_element(&el);
        insert_new_elements(&mut scene.elements, vec![el], env.as_mut()).map_err(failed)?;
        if is_frame_like {
            add_elements_in_new_frame(&mut scene.elements, &id, env.as_mut()).map_err(failed)?;
        }
        // pointer down with a drawing tool clears the selection
        // (`clearSelectionIfNotUsingSelection`); pointer up selects the new
        // element, unless it's a freedraw stroke
        *current = ElementsState::default();
        if !is_freedraw {
            current.selected_element_ids.insert(id.clone());
        }
        Ok(id)
    }

    /// Delete elements as the web app's delete action does (bound text goes
    /// with its container, arrows are unbound, frames take their children).
    /// `ids` default to the selection; the selection afterwards is what the
    /// web app leaves (usually nothing). Returns the ids marked deleted.
    ///
    /// With no `ids` while the line editor is open (see
    /// [`Self::line_editor`]), the selected points are deleted instead (the
    /// line, when they are all of its points); without a selected point,
    /// nothing is.
    #[uniffi::method(default(ids = None))]
    pub fn delete_elements(
        &self,
        ids: Option<Vec<String>>,
    ) -> Result<Vec<String>, ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        if ids.is_none() {
            let editing = guard.selection.selected_linear_element.clone();
            if let Some(outcome) = line_editor::delete_selected_points(&mut guard) {
                line_editor::apply_line_outcome(&mut guard, &outcome);
                return Ok(editing
                    .map(|l| l.element_id)
                    .filter(|id| {
                        guard
                            .scene
                            .elements
                            .iter()
                            .any(|e| &e.id == id && e.is_deleted)
                    })
                    .into_iter()
                    .collect());
            }
        }
        let Inner {
            scene,
            env,
            selection: current,
            ..
        } = &mut *guard;
        let state = action_state(ids.as_deref(), current, &scene.elements);
        let result = action_delete_selected(&mut scene.elements, &state, true, env.as_mut())
            .map_err(failed)?;
        *current = result.state;
        Ok(result.deleted_ids)
    }

    /// Duplicate elements (Cmd+D); the copies become the selection. `ids`
    /// default to the selection. Returns the ids of the copies.
    ///
    /// With no `ids` while the line editor is open, the selected points are
    /// duplicated instead, and no id is returned.
    #[uniffi::method(default(ids = None))]
    pub fn duplicate_elements(
        &self,
        ids: Option<Vec<String>>,
    ) -> Result<Vec<String>, ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        if ids.is_none() {
            if let Some(outcome) = line_editor::duplicate_selected_points(&mut guard) {
                line_editor::apply_line_outcome(&mut guard, &outcome);
                return Ok(Vec::new());
            }
        }
        let Inner {
            scene,
            env,
            selection: current,
            ..
        } = &mut *guard;
        let state = action_state(ids.as_deref(), current, &scene.elements);
        let duplicated = action_duplicate_selection(&mut scene.elements, &state, env.as_mut())
            .map_err(failed)?
            .duplicated_ids;
        *current = selection_of(&duplicated, &scene.elements, &state, false);
        Ok(duplicated)
    }

    /// Change the stacking order of elements (`ids` default to the
    /// selection). Returns the ids that moved.
    #[uniffi::method(default(ids = None))]
    pub fn reorder(
        &self,
        ids: Option<Vec<String>>,
        order: ZOrder,
    ) -> Result<Vec<String>, ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        let Inner {
            scene,
            env,
            selection: current,
            ..
        } = &mut *guard;
        let state = action_state(ids.as_deref(), current, &scene.elements);
        let els = &mut scene.elements;
        let env = env.as_mut();
        match order {
            ZOrder::SendBackward => action_send_backward(els, &state, env),
            ZOrder::BringForward => action_bring_forward(els, &state, env),
            ZOrder::SendToBack => action_send_to_back(els, &state, env),
            ZOrder::BringToFront => action_bring_to_front(els, &state, env),
        }
        .map_err(failed)
    }

    /// Group elements (`ids` default to the selection); the new group
    /// becomes the selection. Returns the new group id, or `None` if they
    /// can't be grouped.
    #[uniffi::method(default(ids = None))]
    pub fn group(&self, ids: Option<Vec<String>>) -> Result<Option<String>, ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        let Inner {
            scene,
            env,
            selection: current,
            ..
        } = &mut *guard;
        let state = action_state(ids.as_deref(), current, &scene.elements);
        let Some(result) =
            action_group(&mut scene.elements, &state, env.as_mut()).map_err(failed)?
        else {
            return Ok(None);
        };
        *current = result.state;
        Ok(result.new_group_id)
    }

    /// Ungroup the outermost groups of the given elements (`ids` default to
    /// the selection); their members stay selected. Returns changed ids.
    #[uniffi::method(default(ids = None))]
    pub fn ungroup(&self, ids: Option<Vec<String>>) -> Result<Vec<String>, ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        let Inner {
            scene,
            env,
            selection: current,
            ..
        } = &mut *guard;
        let state = action_state(ids.as_deref(), current, &scene.elements);
        let result = action_ungroup(&mut scene.elements, &state, env.as_mut()).map_err(failed)?;
        *current = result.state;
        Ok(result.changed_ids)
    }

    /// Copy elements (`ids` default to the selection) in the web app's
    /// clipboard format, so they can be pasted into excalidraw.com and back.
    /// As on the web, the copy includes the rest of each selected group,
    /// containers' labels and frames' children.
    #[uniffi::method(default(ids = None))]
    pub fn copy(&self, ids: Option<Vec<String>>) -> String {
        let inner = self.lock();
        // `actionCopy`: the selection with its groups, bound text and frame
        // children
        let state = action_state(ids.as_deref(), &inner.selection, &inner.scene.elements);
        let positions = get_selected_elements(
            &inner.scene.elements,
            &state.selected_element_ids,
            SelectedElementsOpts {
                include_bound_text_element: true,
                include_elements_in_frames: true,
            },
        );
        inner.scene.clipboard_json(&positions)
    }

    /// Paste clipboard JSON (from [`Self::copy`] or excalidraw.com), centred
    /// on scene coordinates (x, y), snapped to the grid when grid mode is
    /// on. Pasted elements join the frame under (x, y). Skeleton clipboard
    /// data (`"programmaticAPI": true`) is converted first. The pasted
    /// elements become the selection and the selection tool becomes active.
    /// Returns the new ids.
    pub fn paste(
        &self,
        clipboard_json: String,
        x: f64,
        y: f64,
    ) -> Result<Vec<String>, ExcalidrawError> {
        let v: Value =
            serde_json::from_str(&clipboard_json).map_err(|e| ExcalidrawError::InvalidJson {
                reason: e.to_string(),
            })?;
        let pasted = v.get("elements").and_then(Value::as_array).cloned().ok_or(
            ExcalidrawError::InvalidJson {
                reason: "no elements".into(),
            },
        )?;
        let mut guard = self.edit_measuring(Capture::Now(CaptureUpdateAction::Immediately));
        let grid_size = guard.effective_grid_size();
        let ctx = guard.hit_test_context();
        let new_ids = {
            let Inner { scene, env, .. } = &mut *guard;
            // `data.programmaticAPI`: the clipboard holds element skeletons
            let pasted = if v.get("programmaticAPI").and_then(Value::as_bool) == Some(true) {
                convert_to_excalidraw_elements_core(
                    &pasted,
                    ConvertOptions::default(),
                    &self.measurer,
                    env.as_mut(),
                )
                .map_err(failed)?
                .iter()
                .map(Element::to_json)
                .collect()
            } else {
                pasted
            };
            // `addMissingFiles`
            if let Some(Value::Object(files)) = v.get("files") {
                for (k, f) in files {
                    scene.files.entry(k.clone()).or_insert_with(|| f.clone());
                }
            }
            // `App.clipboard.ts`: `addElementsFromPasteOrLibrary({...,
            // retainSeed: isPlainPaste, preserveFrameChildrenOrder: true})`;
            // a plain paste is text-only, which this isn't
            paste_elements_with_context(
                &mut scene.elements,
                &pasted,
                x,
                y,
                PasteOptions {
                    grid_size,
                    retain_seed: false,
                    preserve_frame_children_order: true,
                },
                &ctx,
                &self.measurer,
                env.as_mut(),
            )
            .map_err(failed)?
        };
        guard.check_measure()?;
        guard.finish_insert(&new_ids);
        Ok(new_ids)
    }

    /// Change a style property of elements (and, as upstream, their bound
    /// text), using the web app's action names: `changeStrokeColor`
    /// (`{"color":"#e03131"}`), `changeBackgroundColor`, `changeFillStyle`
    /// (`"hachure"`), `changeStrokeWidth` (`"thin"|"medium"|"bold"`),
    /// `changeSloppiness` (0-2), `changeStrokeStyle`, `changeOpacity`,
    /// `changeFontSize` (20), `increaseFontSize`, `decreaseFontSize`,
    /// `changeFontFamily` (`{"currentItemFontFamily":5}`), `changeTextAlign`,
    /// `changeVerticalAlign`, `changeRoundness` (`"round"|"sharp"`),
    /// `changeArrowhead` (`{"position":"end","type":"triangle"}`),
    /// `changeArrowType` (`"sharp"|"round"`). `ids` default to the
    /// selection. Returns the changed ids.
    #[uniffi::method(default(ids = None))]
    pub fn set_property(
        &self,
        ids: Option<Vec<String>>,
        action: String,
        value_json: String,
    ) -> Result<Vec<String>, ExcalidrawError> {
        let value: Value = if value_json.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&value_json).map_err(|e| ExcalidrawError::InvalidJson {
                reason: e.to_string(),
            })?
        };
        let property = Property::from_action(&action, &value).map_err(failed)?;
        self.edit_measured(Capture::Now(CaptureUpdateAction::Immediately), |inner| {
            let Inner {
                scene,
                env,
                selection: current,
                ..
            } = inner;
            let ids = ids.unwrap_or_else(|| current.selected_element_ids.iter().cloned().collect());
            let target = PropertyTarget {
                selected_ids: &ids,
                editing_text_id: None,
            };
            Ok(change_property(
                &mut scene.elements,
                target,
                &property,
                &self.measurer,
                env.as_mut(),
            ))
        })
    }

    /// Set a text element's text as typing it into the web editor and
    /// leaving the editor would: the change is applied (`onChange`), a
    /// container grows or shrinks to fit (`updateWysiwygStyle`), then the
    /// edit is committed (`handleSubmit`): re-wrapped, and deleted if empty.
    /// Returns whether the element was deleted.
    pub fn set_text(&self, text_id: String, text: String) -> Result<bool, ExcalidrawError> {
        self.edit_measured(Capture::Now(CaptureUpdateAction::Immediately), |inner| {
            let Inner {
                scene,
                env,
                container_cache,
                ..
            } = inner;
            if scene.get(&text_id).and_then(Element::text).is_none() {
                return Err(ExcalidrawError::NoSuchElement { id: text_id });
            }
            text_edit_change(
                &mut scene.elements,
                &text_id,
                &text,
                None,
                &self.measurer,
                env.as_mut(),
            );
            text_edit_fit_container(
                &mut scene.elements,
                &text_id,
                container_cache,
                &self.measurer,
                env.as_mut(),
            );
            let committed = commit_text_edit(
                &mut scene.elements,
                &text_id,
                &text,
                None,
                container_cache,
                &self.measurer,
                env.as_mut(),
            );
            Ok(committed.is_deleted)
        })
    }

    /// Put a text element inside a shape (or on an arrow) as its label.
    /// False when it can't be bound, or the app's measurer failed.
    pub fn bind_text(&self, container_id: String, text_id: String) -> bool {
        self.edit_measured(Capture::Now(CaptureUpdateAction::Immediately), |inner| {
            let Inner {
                scene,
                env,
                container_cache,
                ..
            } = inner;
            Ok(bind_text(
                &mut scene.elements,
                &[container_id, text_id],
                container_cache,
                &self.measurer,
                env.as_mut(),
            ))
        })
        .unwrap_or(false)
    }

    /// Detach the labels of the given containers. Returns the freed text
    /// ids (none if the app's measurer failed).
    pub fn unbind_text(&self, container_ids: Vec<String>) -> Vec<String> {
        self.edit_measured(Capture::Now(CaptureUpdateAction::Immediately), |inner| {
            let Inner {
                scene,
                env,
                container_cache,
                ..
            } = inner;
            Ok(unbind_text(
                &mut scene.elements,
                &container_ids,
                container_cache,
                &self.measurer,
                env.as_mut(),
            ))
        })
        .unwrap_or_default()
    }

    /// Attach an arrow end to a shape; the end snaps to the outline (orbit)
    /// or to `(focus_x, focus_y)` inside it, in scene coordinates.
    pub fn bind_arrow(
        &self,
        arrow_id: String,
        end: ArrowEnd,
        target_id: String,
        mode: ArrowBindMode,
        focus_x: f64,
        focus_y: f64,
    ) -> bool {
        let mode = match mode {
            ArrowBindMode::Orbit => BindMode::Orbit,
            ArrowBindMode::Inside => BindMode::Inside,
        };
        let mut guard = self.edit(Capture::GestureAware);
        let Inner { scene, env, .. } = &mut *guard;
        bind_arrow_end(
            &mut scene.elements,
            &arrow_id,
            &target_id,
            mode,
            end.into(),
            [focus_x, focus_y],
            env.as_mut(),
        )
    }

    /// Detach an arrow end. Returns the id of the shape it was bound to.
    pub fn unbind_arrow(&self, arrow_id: String, end: ArrowEnd) -> Option<String> {
        let mut guard = self.edit(Capture::GestureAware);
        let Inner { scene, env, .. } = &mut *guard;
        unbind_arrow_end(&mut scene.elements, &arrow_id, end.into(), env.as_mut())
    }

    /// Start a resize/rotate gesture on elements (pointer down on a
    /// handle); `ids` default to the selection.
    #[uniffi::method(default(ids = None))]
    pub fn begin_transform(&self, ids: Option<Vec<String>>) {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let ids = ids.unwrap_or_else(|| guard.selected_ids());
        guard.gesture = Some(Gesture::new(&guard.scene.elements, &ids));
    }

    /// Move the pointer of the current gesture to scene point (x, y).
    /// `handle` is `"n"`, `"s"`, `"e"`, `"w"`, `"ne"`, `"nw"`, `"se"`, `"sw"`
    /// or `"rotation"`. Bound text and arrows follow, as on the web.
    pub fn update_transform(
        &self,
        handle: String,
        x: f64,
        y: f64,
        modifiers: TransformModifiers,
    ) -> Result<bool, ExcalidrawError> {
        let handle = TransformHandleType::parse(&handle)
            .ok_or_else(|| failed(format!("unknown handle {handle}")))?;
        self.edit_measured(Capture::Now(CaptureUpdateAction::Eventually), |inner| {
            let Inner {
                scene,
                env,
                gesture,
                ..
            } = inner;
            let g = gesture
                .as_ref()
                .ok_or_else(|| failed("no transform in progress; call begin_transform"))?;
            let opts = TransformOptions {
                should_rotate_with_discrete_angle: modifiers.snap_angle,
                should_resize_from_center: modifiers.from_center,
                should_maintain_aspect_ratio: modifiers.keep_aspect_ratio,
            };
            Ok(transform_elements(
                &mut scene.elements,
                &g.originals,
                handle,
                &g.ids,
                opts,
                [x, y],
                g.center,
                &self.measurer,
                env.as_mut(),
            ))
        })
    }

    /// End the current resize/rotate gesture. As on the web, the
    /// transformed elements then join or leave frames by their new geometry.
    pub fn end_transform(&self) -> Result<(), ExcalidrawError> {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        guard.end_transform()
    }

    /// Undo the last change, as Cmd+Z on the web: entries that no longer
    /// change anything visible (e.g. their elements were deleted by a
    /// collaborator) are skipped. Ignored during a resize/rotate gesture.
    /// Returns whether the scene changed (false, with nothing undone, if the
    /// app's measurer failed).
    pub fn undo(&self) -> bool {
        self.perform_history(true)
    }

    /// Redo the last undone change (Cmd+Shift+Z). Returns whether the scene
    /// changed (false, with nothing redone, if the app's measurer failed).
    pub fn redo(&self) -> bool {
        self.perform_history(false)
    }

    /// Whether there is something to undo.
    pub fn can_undo(&self) -> bool {
        !self.lock().history.is_undo_stack_empty()
    }

    /// Whether there is something to redo.
    pub fn can_redo(&self) -> bool {
        !self.lock().history.is_redo_stack_empty()
    }

    /// Forget the undo and redo stacks, e.g. after saving (`history.clear()`).
    pub fn clear_history(&self) {
        let mut guard = self.edit_history();
        guard.history.clear();
        guard.history.take_events();
        // `clear` triggers no event upstream; the app is told here so its
        // buttons can follow
        let listener = guard.history_listener.clone();
        drop(guard);
        if let Some(listener) = listener {
            listener.on_history_changed(false, false);
        }
    }

    /// Set the canvas background (`viewBackgroundColor`), an undoable change
    /// as `changeViewBackgroundColor` on the web.
    pub fn set_view_background_color(&self, color: String) {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        guard
            .scene
            .app_state
            .insert("viewBackgroundColor".into(), Value::String(color));
    }

    /// Set (or with `None`, remove) the listener told when undo or redo
    /// become available or unavailable.
    pub fn set_history_listener(&self, listener: Option<Arc<dyn HistoryListener>>) {
        self.lock().history_listener = listener;
    }

    /// Start (or stop) collecting the store's increments for sync: each
    /// local change as `{type: "durable"|"ephemeral", change, delta?}`, the
    /// JSON upstream's `onIncrement` callback receives. Collecting also
    /// makes `Eventually` edits emit ephemeral increments.
    pub fn enable_increments(&self, enabled: bool) {
        self.lock().store.set_increments_enabled(enabled);
    }

    /// The increments since the last call, as a JSON array (empty when
    /// collection is off).
    pub fn take_increments(&self) -> String {
        let increments: Vec<Value> = self
            .lock()
            .store
            .take_increments()
            .iter()
            .map(|i| i.to_json())
            .collect();
        stringify(&Value::Array(increments), 0)
    }

    /// The scene as a list of drawing commands for a native renderer, in
    /// scene coordinates and paint order (see [`DisplayList`]). `dark`
    /// applies the web app's dark-theme color filter.
    ///
    /// The background is the scene's `viewBackgroundColor` (white if unset)
    /// and frames are drawn as the scene's `frameRendering` says. Sticky-note
    /// date footers use the document's clock in UTC: the local time zone is
    /// not known here.
    ///
    /// `viewport` is the part of the scene on screen, in scene coordinates:
    /// only elements whose bounds intersect it are listed (as the web
    /// editor's renderer culls with `isElementInViewport`), and a label goes
    /// with its container. Pass it while editing, so that a large scene costs
    /// what is visible; `None` lists everything.
    #[uniffi::method(default(viewport = None))]
    pub fn display_list(&self, dark: bool, viewport: Option<Bounds>) -> DisplayList {
        self.build_display_list(dark, viewport, true)
    }

    /// A [`DisplayListSession`] on this document in the `dark` or light
    /// theme: its `update(viewport)` returns only the items that changed
    /// since its previous update (and the paint order of all of them), for
    /// a renderer that keeps the items it was sent. Each consumer needs its
    /// own session. The session keeps the document alive.
    pub fn display_list_session(self: Arc<Self>, dark: bool) -> Arc<DisplayListSession> {
        Arc::new(DisplayListSession::new(self, dark))
    }

    /// The scene as an SVG document, as excalidraw.com's "Export image" →
    /// SVG does (`exportToSvg`). The bundled fonts its texts use are
    /// embedded as `@font-face` rules with data URLs (whole unicode-range
    /// faces, as TrueType: upstream subsets them to the glyphs used) unless
    /// `skipInliningFonts` is `true`, which leaves the fonts referenced by
    /// family name only.
    ///
    /// `config_json` is an optional JSON object of upstream's export
    /// options: `theme` (`"light"`/`"dark"`), `canvasBackgroundColor` (a CSS
    /// color, or `false` for none), `padding`, `scale`, `x`, `y`, `width`,
    /// `height`, `maxWidthOrHeight`, `widthOrHeight`, `fit`
    /// (`"none"`/`"contain"`), `origin` (`"canvas"`/`"content"`),
    /// `position` (`"center"`/`"topLeft"`), `frames`
    /// (`{"name","outline","clip"}` booleans), `embedScene` (embed the scene
    /// in `<metadata>` so the SVG can be opened again), `skipInliningFonts`,
    /// `reuseImages`, `renderEmbeddables`. Unknown keys and values of the wrong type are
    /// ignored; a non-object is `InvalidJson`.
    #[uniffi::method(default(config_json = None))]
    pub fn export_svg(&self, config_json: Option<String>) -> Result<String, ExcalidrawError> {
        let mut config = ExportConfig::default();
        if let Some(json) = config_json.as_deref().filter(|j| !j.trim().is_empty()) {
            config.apply_json(&parse_object(json)?);
        }
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        config.now_ms = env.now_ms() as f64;
        config.source = scene.source.clone();
        let elements: Vec<Value> = scene.visible().map(Element::to_json).collect();
        self.measurer.run(|| {
            let svg = export_to_svg_with_font_faces(
                &elements,
                &scene.app_state,
                &scene.files,
                &config,
                &self.measurer,
                env.as_mut(),
                &export::font_face_declarations,
            );
            Ok(svg.to_svg_string())
        })
    }
}

/// `appState.frameRendering`, defaulting each missing flag to on.
fn frame_rendering(app_state: &serde_json::Map<String, Value>) -> FrameRendering {
    let mut fr = FrameRendering::default();
    if let Some(Value::Object(o)) = app_state.get("frameRendering") {
        let flag = |k: &str, d: bool| o.get(k).and_then(Value::as_bool).unwrap_or(d);
        fr = FrameRendering {
            enabled: flag("enabled", fr.enabled),
            name: flag("name", fr.name),
            outline: flag("outline", fr.outline),
            clip: flag("clip", fr.clip),
        };
    }
    fr
}

/// A bundled font file: one `@font-face` of an Excalidraw font family.
#[derive(uniffi::Record)]
pub struct FontFile {
    /// CSS family name as it appears in display-list text runs, e.g.
    /// `"Excalifont"`.
    pub family: String,
    /// The file name without extension, unique per face.
    pub name: String,
    /// The code points this face is used for, as inclusive ranges, in the
    /// order the browser tries faces of one family (first match wins).
    /// Empty means all of Unicode.
    pub unicode_ranges: Vec<UnicodeRange>,
    /// TrueType data, ready for `Typeface.Builder` / `CGFont`.
    pub data: Vec<u8>,
}

/// An inclusive range of Unicode code points.
#[derive(uniffi::Record)]
pub struct UnicodeRange {
    pub start: u32,
    pub end: u32,
}

/// The licence of a bundled font family, to show in an app's licences
/// screen.
#[derive(uniffi::Record)]
pub struct FontLicense {
    pub family: String,
    /// SPDX id: `"OFL-1.1"` or `"MIT"`.
    pub spdx: String,
    pub copyright: String,
    /// The full licence text.
    pub text: String,
}

/// Every bundled font file, for drawing display-list text with the same
/// fonts the layout was measured with. Faces of one family are listed in
/// the order to try them for a character.
#[uniffi::export]
pub fn bundled_fonts() -> Vec<FontFile> {
    // CSS tries the last-declared face of a family first
    excalidraw_crossbuild_fonts::all_faces()
        .iter()
        .rev()
        .map(|f| FontFile {
            family: f.family_name().to_owned(),
            name: f.file_stem().to_owned(),
            unicode_ranges: f
                .unicode_ranges()
                .iter()
                .map(|&(start, end)| UnicodeRange { start, end })
                .collect(),
            data: f.data().to_vec(),
        })
        .collect()
}

/// The licences of the bundled font families.
#[uniffi::export]
pub fn font_licenses() -> Vec<FontLicense> {
    excalidraw_crossbuild_fonts::Family::ALL
        .iter()
        .map(|&family| {
            let l = family.license();
            let text = match l.spdx {
                "MIT" => {
                    include_str!("../../excalidraw-crossbuild-fonts/LICENSES/MIT-ComicShanns.txt")
                }
                _ => include_str!("../../excalidraw-crossbuild-fonts/LICENSES/OFL-1.1.txt"),
            };
            FontLicense {
                family: family.css_name().to_owned(),
                spdx: l.spdx.to_owned(),
                copyright: l.copyright.to_owned(),
                text: text.to_owned(),
            }
        })
        .collect()
}

/// Not exported to Kotlin and Swift.
impl ExcalidrawDocument {
    /// [`ExcalidrawDocument::display_list`], built with or without the
    /// document's display-list cache.
    fn build_display_list(
        &self,
        dark: bool,
        viewport: Option<Bounds>,
        cached: bool,
    ) -> DisplayList {
        self.build_core_display_list(dark, viewport, cached)
            .0
            .into()
    }

    /// [`ExcalidrawDocument::build_display_list`] before the conversion to
    /// FFI types, and the ids of the scene's non-deleted iframe-like
    /// elements (whose items are followed by their placeholder labels), from
    /// one lock of the document.
    pub(crate) fn build_core_display_list(
        &self,
        dark: bool,
        viewport: Option<Bounds>,
        cached: bool,
    ) -> (CoreDisplayList, HashSet<String>) {
        let mut guard = self.lock();
        let Inner {
            scene,
            env,
            display_list_cache,
            ..
        } = &mut *guard;
        let view_background = scene
            .app_state
            .get("viewBackgroundColor")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty())
            .unwrap_or("#ffffff")
            .to_owned();
        let config = DisplayListConfig {
            dark,
            // upstream's static canvas: `canvasBackgroundColor:
            // appState.viewBackgroundColor` (fills "outline" arrowheads)
            canvas_background_color: view_background.clone(),
            frame_rendering: frame_rendering(&scene.app_state),
            now_ms: env.now_ms() as f64,
            utc_offset_minutes: 0.0,
            viewport: viewport.map(|b| [b.x1, b.y1, b.x2, b.y2]),
            ..DisplayListConfig::default()
        };
        let cache = &mut display_list_cache[usize::from(dark)];
        self.measurer.begin();
        let list = if cached {
            build_display_list_cached(
                &scene.elements,
                &view_background,
                &config,
                &self.measurer,
                env.as_mut(),
                cache,
            )
        } else {
            build_display_list(
                &scene.elements,
                &view_background,
                &config,
                &self.measurer,
                env.as_mut(),
            )
        };
        // drawing can't fail: when the app's measurer failed, the list is
        // drawn with the bundled fonts' widths, and fragments built from
        // them aren't kept
        if self.measurer.take_failure().is_some() {
            *cache = DisplayListCache::default();
        }
        let iframe_likes = scene
            .elements
            .iter()
            .filter(|e| !e.is_deleted && is_iframe_like_element(e))
            .map(|e| e.id.clone())
            .collect();
        (list, iframe_likes)
    }

    /// The display list built without the cache, for tests that check the
    /// cached build gives the same result.
    #[doc(hidden)]
    pub fn display_list_uncached(&self, dark: bool, viewport: Option<Bounds>) -> DisplayList {
        self.build_display_list(dark, viewport, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use excalidraw_crossbuild_core::text::measurements::char_width;

    /// Fails while `failing` is set; 10px a character otherwise.
    struct Switch(std::sync::atomic::AtomicBool);

    impl TextMeasurer for Switch {
        fn line_width(&self, text: String, _font: String) -> Result<f64, MeasureError> {
            if self.0.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(MeasureError::Failed {
                    reason: "boom".into(),
                });
            }
            Ok(text.encode_utf16().count() as f64 * 10.0)
        }
    }

    #[test]
    fn a_failure_falls_back_to_the_bundled_fonts_and_clears_the_char_cache() {
        let font = "20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji";
        let app = Arc::new(Switch(true.into()));
        let m = Measurer::new(Some(app.clone()));
        m.begin();
        let fallback = char_width("a", font, &m);
        assert_eq!(fallback, bundled_measurer().line_width("a", font));
        assert!(m.char_width_cache().unwrap().get_cache(font).is_some());
        assert!(m.check().is_err());
        assert!(m.char_width_cache().unwrap().get_cache(font).is_none());
        // the failure was taken: the next call asks the app again
        app.0.store(false, std::sync::atomic::Ordering::SeqCst);
        m.begin();
        assert_eq!(char_width("a", font, &m), 10.0);
        assert!(m.check().is_ok());
    }
}
