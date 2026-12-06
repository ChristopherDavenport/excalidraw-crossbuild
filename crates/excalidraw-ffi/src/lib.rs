//! UniFFI bindings for `excalidraw-core`, consumed from Kotlin and Swift.
//!
//! Elements cross the boundary as JSON strings in Excalidraw's own format, so
//! the mobile side sees exactly what the web app would, and edits are
//! expressed as JS-style partial updates (`{"x": 10, "strokeColor": "#e03131"}`),
//! like `mutateElement` upstream.
//!
//! Text layout needs real font metrics: the app implements [`TextMeasurer`]
//! with the platform's text APIs (Android `Paint.measureText`, iOS
//! CoreText) using the Excalidraw font files.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use excalidraw_fonts::FontMeasurer;

use excalidraw_core::actions::delete::action_delete_selected;
use excalidraw_core::actions::duplicate::action_duplicate_selection;
use excalidraw_core::actions::frame::{
    update_frame_membership_after_drag, update_frame_membership_after_resize,
};
use excalidraw_core::actions::group::{action_group, action_ungroup};
use excalidraw_core::actions::insert::{insert_new_elements, paste_elements, PasteOptions};
use excalidraw_core::actions::new_element::new_element_from_json;
use excalidraw_core::actions::selection::{
    get_selected_elements, select_groups_for_selected_elements, SelectedElementsOpts,
};
use excalidraw_core::actions::zindex::{
    action_bring_forward, action_bring_to_front, action_send_backward, action_send_to_back,
};
use excalidraw_core::actions::ElementsState;
use excalidraw_core::env::{Env, SystemEnv};
use excalidraw_core::geometry::binding::StartOrEnd;
use excalidraw_core::geometry::bounds::get_common_bounds_of;
use excalidraw_core::geometry::drag_elements::drag_selected_elements;
use excalidraw_core::geometry::drag_elements::get_selected_element_ids;
use excalidraw_core::geometry::frame::HitTestContext;
use excalidraw_core::geometry::type_checks::ElementsMap;
use excalidraw_core::json::stringify;
use excalidraw_core::model::BindMode;
use excalidraw_core::model::Element;
use excalidraw_core::mutate::scene_mutate_element;
use excalidraw_core::obsidian::{is_excalidraw_markdown, parse_excalidraw_md, ObsidianDocument};
use excalidraw_core::reconcile::{reconcile_elements, LocalInProgress};
use excalidraw_core::render::display_list::{build_display_list, DisplayListConfig};
use excalidraw_core::render::export::{export_to_svg, ExportConfig};
use excalidraw_core::render::static_svg::FrameRendering;
use excalidraw_core::restore::{load_scene, restore_elements, RestoreOptions};
use excalidraw_core::scene::Scene;
use excalidraw_core::text::measurements::{CharWidthCache, TextMeasurer as CoreMeasurer};
use excalidraw_core::transform::bound_text::OriginalContainerCache;
use excalidraw_core::transform::{
    bind_arrow_end, bind_text, change_property, commit_text_edit, text_edit_change,
    text_edit_fit_container, transform_elements, unbind_arrow_end, unbind_text, Property,
    PropertyTarget, TransformHandleType, TransformOptions,
};
use serde_json::Value;

uniffi::setup_scaffolding!();

mod render;

pub use render::{
    path_to_svg, ClipRect, DisplayItem, DisplayList, DrawFill, DrawPrimitive, DrawStroke, FillRule,
    FrameClip, ImageCrop, ItemTransform, PathCommand, TextAnchor,
};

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

/// Optionally implemented by the app to replace the bundled fonts: the advance width in CSS px of one line of text
/// (no newlines) in `font`, a CSS font string such as
/// `"20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji"`, as a browser
/// canvas `measureText(text).width` would report it.
#[uniffi::export(with_foreign)]
pub trait TextMeasurer: Send + Sync {
    fn line_width(&self, text: String, font: String) -> f64;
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

impl CoreMeasurer for Measurer {
    fn line_width(&self, text: &str, font: &str) -> f64 {
        match self {
            Measurer::Bundled(m) => m.line_width(text, font),
            Measurer::Foreign { inner, .. } => inner.line_width(text.to_owned(), font.to_owned()),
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
struct Gesture {
    ids: Vec<String>,
    originals: Vec<Element>,
    center: [f64; 2],
}

struct Inner {
    scene: Scene,
    env: Box<dyn Env + Send>,
    container_cache: OriginalContainerCache,
    gesture: Option<Gesture>,
    /// The Obsidian `.excalidraw.md` file the scene was opened from, kept to
    /// write it back with its notes and frontmatter.
    obsidian: Option<ObsidianDocument>,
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
    /// The document's state. A panic during an earlier call (e.g. the app's
    /// `TextMeasurer` threw) poisons the mutex; the document stays usable,
    /// with whatever that call had changed before it failed, as an
    /// exception in the web editor would leave it.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with_scene(scene: Scene, env: Box<dyn Env + Send>, measurer: Measurer) -> Self {
        Self {
            inner: Mutex::new(Inner {
                scene,
                env,
                container_cache: OriginalContainerCache::default(),
                gesture: None,
                obsidian: None,
            }),
            measurer,
        }
    }
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// An empty scene. Text is measured with the bundled Excalidraw fonts
    /// unless `measurer` is given.
    #[uniffi::constructor(default(measurer = None))]
    pub fn new_empty(measurer: Option<Arc<dyn TextMeasurer>>) -> Self {
        Self::with_scene(
            Scene::default(),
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
        let scene = load_scene(&bytes, None, RestoreOptions::default(), &fm, env.as_mut())
            .map_err(|e| ExcalidrawError::InvalidFile {
                reason: e.to_string(),
            })?;
        let obsidian = std::str::from_utf8(&bytes)
            .ok()
            .filter(|text| is_excalidraw_markdown(text))
            .and_then(|text| parse_excalidraw_md(text).ok());
        Ok(Self {
            inner: Mutex::new(Inner {
                scene,
                env,
                container_cache: OriginalContainerCache::default(),
                gesture: None,
                obsidian,
            }),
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
    pub fn update_element(
        &self,
        id: String,
        updates_json: String,
    ) -> Result<bool, ExcalidrawError> {
        let updates = parse_object(&updates_json)?;
        let mut guard = self.lock();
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
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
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
        let mut guard = self.lock();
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
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        let remote = restore_elements(
            &raw,
            None,
            RestoreOptions::none(),
            &self.measurer,
            env.as_mut(),
        );
        let local = std::mem::take(&mut scene.elements);
        match reconcile_elements(
            local.clone(),
            remote,
            &LocalInProgress::default(),
            env.as_mut(),
        ) {
            Ok(merged) => {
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
    /// and add it on top. Returns the new element's id.
    pub fn create_element(
        &self,
        element_type: String,
        opts_json: String,
    ) -> Result<String, ExcalidrawError> {
        let opts = parse_object(&opts_json)?;
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        let el = new_element_from_json(&element_type, &opts, &self.measurer, env.as_mut())
            .map_err(failed)?;
        let id = el.id.clone();
        insert_new_elements(&mut scene.elements, vec![el], env.as_mut()).map_err(failed)?;
        Ok(id)
    }

    /// Delete elements as the web app's delete action does (bound text goes
    /// with its container, arrows are unbound, frames take their children).
    /// Returns the ids marked deleted.
    pub fn delete_elements(&self, ids: Vec<String>) -> Result<Vec<String>, ExcalidrawError> {
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        let state = selection(&ids, &scene.elements);
        Ok(
            action_delete_selected(&mut scene.elements, &state, true, env.as_mut())
                .map_err(failed)?
                .deleted_ids,
        )
    }

    /// Duplicate elements (Cmd+D). Returns the ids of the copies.
    pub fn duplicate_elements(&self, ids: Vec<String>) -> Result<Vec<String>, ExcalidrawError> {
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        let state = selection(&ids, &scene.elements);
        Ok(
            action_duplicate_selection(&mut scene.elements, &state, env.as_mut())
                .map_err(failed)?
                .duplicated_ids,
        )
    }

    /// Change the stacking order of elements. Returns the ids that moved.
    pub fn reorder(&self, ids: Vec<String>, order: ZOrder) -> Result<Vec<String>, ExcalidrawError> {
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        let state = selection(&ids, &scene.elements);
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

    /// Group elements. Returns the new group id, or `None` if they can't be grouped.
    pub fn group(&self, ids: Vec<String>) -> Result<Option<String>, ExcalidrawError> {
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        let state = selection(&ids, &scene.elements);
        Ok(action_group(&mut scene.elements, &state, env.as_mut())
            .map_err(failed)?
            .and_then(|r| r.new_group_id))
    }

    /// Ungroup the outermost groups of the given elements. Returns changed ids.
    pub fn ungroup(&self, ids: Vec<String>) -> Result<Vec<String>, ExcalidrawError> {
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        let state = selection(&ids, &scene.elements);
        Ok(action_ungroup(&mut scene.elements, &state, env.as_mut())
            .map_err(failed)?
            .changed_ids)
    }

    /// Copy elements in the web app's clipboard format, so they can be pasted
    /// into excalidraw.com and back. As on the web, the copy includes the
    /// rest of each selected group, containers' labels and frames' children.
    pub fn copy(&self, ids: Vec<String>) -> String {
        let inner = self.lock();
        // `actionCopy`: the selection with its groups, bound text and frame
        // children
        let state = selection(&ids, &inner.scene.elements);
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
    /// on scene coordinates (x, y). Returns the new ids.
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
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        if let Some(Value::Object(files)) = v.get("files") {
            for (k, f) in files {
                scene.files.insert(k.clone(), f.clone());
            }
        }
        paste_elements(
            &mut scene.elements,
            &pasted,
            x,
            y,
            PasteOptions::default(),
            &self.measurer,
            env.as_mut(),
        )
        .map_err(failed)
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
    /// `changeArrowType` (`"sharp"|"round"`). Returns the changed ids.
    pub fn set_property(
        &self,
        ids: Vec<String>,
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
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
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
    }

    /// Set a text element's text as typing it into the web editor and
    /// leaving the editor would: the change is applied (`onChange`), a
    /// container grows or shrinks to fit (`updateWysiwygStyle`), then the
    /// edit is committed (`handleSubmit`): re-wrapped, and deleted if empty.
    /// Returns whether the element was deleted.
    pub fn set_text(&self, text_id: String, text: String) -> Result<bool, ExcalidrawError> {
        let mut guard = self.lock();
        let Inner {
            scene,
            env,
            container_cache,
            ..
        } = &mut *guard;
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
    }

    /// Put a text element inside a shape (or on an arrow) as its label.
    pub fn bind_text(&self, container_id: String, text_id: String) -> bool {
        let mut guard = self.lock();
        let Inner {
            scene,
            env,
            container_cache,
            ..
        } = &mut *guard;
        bind_text(
            &mut scene.elements,
            &[container_id, text_id],
            container_cache,
            &self.measurer,
            env.as_mut(),
        )
    }

    /// Detach the labels of the given containers. Returns the freed text ids.
    pub fn unbind_text(&self, container_ids: Vec<String>) -> Vec<String> {
        let mut guard = self.lock();
        let Inner {
            scene,
            env,
            container_cache,
            ..
        } = &mut *guard;
        unbind_text(
            &mut scene.elements,
            &container_ids,
            container_cache,
            &self.measurer,
            env.as_mut(),
        )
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
        let mut guard = self.lock();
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
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        unbind_arrow_end(&mut scene.elements, &arrow_id, end.into(), env.as_mut())
    }

    /// Start a resize/rotate gesture on elements (pointer down on a handle).
    pub fn begin_transform(&self, ids: Vec<String>) {
        let mut guard = self.lock();
        let scene = &guard.scene;
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let selected = get_selected_element_ids(&scene.elements, &refs);
        let originals: Vec<Element> = scene
            .elements
            .iter()
            .filter(|e| !e.is_deleted)
            .cloned()
            .collect();
        let map = ElementsMap::non_deleted(&scene.elements);
        let [x1, y1, x2, y2] =
            get_common_bounds_of(selected.iter().filter_map(|id| map.get(id)), map);
        guard.gesture = Some(Gesture {
            ids: selected,
            originals,
            center: [(x1 + x2) / 2.0, (y1 + y2) / 2.0],
        });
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
        let mut guard = self.lock();
        let Inner {
            scene,
            env,
            gesture,
            ..
        } = &mut *guard;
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
    }

    /// End the current resize/rotate gesture. As on the web, the
    /// transformed elements then join or leave frames by their new geometry.
    pub fn end_transform(&self) -> Result<(), ExcalidrawError> {
        let mut guard = self.lock();
        let Inner {
            scene,
            env,
            gesture,
            ..
        } = &mut *guard;
        let Some(g) = gesture.take() else {
            return Ok(());
        };
        let state = select_groups_for_selected_elements(
            &ElementsState::with_selected(g.ids),
            &scene.elements,
        );
        update_frame_membership_after_resize(&mut scene.elements, &state, env.as_mut())
            .map_err(|e| failed(e.to_string()))
    }

    /// The scene as a list of drawing commands for a native renderer, in
    /// scene coordinates and paint order (see [`DisplayList`]). `dark`
    /// applies the web app's dark-theme color filter.
    ///
    /// The background is the scene's `viewBackgroundColor` (white if unset)
    /// and frames are drawn as the scene's `frameRendering` says. Sticky-note
    /// date footers use the document's clock in UTC: the local time zone is
    /// not known here.
    pub fn display_list(&self, dark: bool) -> DisplayList {
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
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
            ..DisplayListConfig::default()
        };
        build_display_list(
            &scene.elements,
            &view_background,
            &config,
            &self.measurer,
            env.as_mut(),
        )
        .into()
    }

    /// The scene as an SVG document, as excalidraw.com's "Export image" →
    /// SVG does (`exportToSvg`). Fonts are referenced by family name, not
    /// embedded.
    ///
    /// `config_json` is an optional JSON object of upstream's export
    /// options: `theme` (`"light"`/`"dark"`), `canvasBackgroundColor` (a CSS
    /// color, or `false` for none), `padding`, `scale`, `x`, `y`, `width`,
    /// `height`, `maxWidthOrHeight`, `widthOrHeight`, `fit`
    /// (`"none"`/`"contain"`), `origin` (`"canvas"`/`"content"`),
    /// `position` (`"center"`/`"topLeft"`), `frames`
    /// (`{"name","outline","clip"}` booleans), `embedScene` (embed the scene
    /// in `<metadata>` so the SVG can be opened again), `reuseImages`,
    /// `renderEmbeddables`. Unknown keys and values of the wrong type are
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
        let svg = export_to_svg(
            &elements,
            &scene.app_state,
            &scene.files,
            &config,
            &self.measurer,
            env.as_mut(),
        );
        Ok(svg.to_svg_string())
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
    excalidraw_fonts::all_faces()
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
    excalidraw_fonts::Family::ALL
        .iter()
        .map(|&family| {
            let l = family.license();
            let text = match l.spdx {
                "MIT" => include_str!("../../excalidraw-fonts/LICENSES/MIT-ComicShanns.txt"),
                _ => include_str!("../../excalidraw-fonts/LICENSES/OFL-1.1.txt"),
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
