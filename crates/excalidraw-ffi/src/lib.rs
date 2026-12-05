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

use std::sync::{Arc, Mutex};

use excalidraw_core::actions::delete::action_delete_selected;
use excalidraw_core::actions::duplicate::action_duplicate_selection;
use excalidraw_core::actions::group::{action_group, action_ungroup};
use excalidraw_core::actions::insert::{insert_new_elements, paste_elements, PasteOptions};
use excalidraw_core::actions::new_element::new_element_from_json;
use excalidraw_core::actions::selection::select_groups_for_selected_elements;
use excalidraw_core::actions::zindex::{
    action_bring_forward, action_bring_to_front, action_send_backward, action_send_to_back,
};
use excalidraw_core::actions::ElementsState;
use excalidraw_core::env::{Env, SystemEnv};
use excalidraw_core::geometry::binding::StartOrEnd;
use excalidraw_core::geometry::bounds::get_common_bounds_of;
use excalidraw_core::geometry::drag_elements::drag_selected_elements;
use excalidraw_core::geometry::drag_elements::get_selected_element_ids;
use excalidraw_core::geometry::type_checks::ElementsMap;
use excalidraw_core::json::stringify;
use excalidraw_core::model::BindMode;
use excalidraw_core::model::Element;
use excalidraw_core::mutate::mutate_element_json;
use excalidraw_core::reconcile::{reconcile_elements, LocalInProgress};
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

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ExcalidrawError {
    #[error("not a valid Excalidraw file: {message}")]
    InvalidFile { message: String },
    #[error("invalid JSON: {message}")]
    InvalidJson { message: String },
    #[error("no element with id {id}")]
    NoSuchElement { id: String },
    #[error("operation failed: {message}")]
    Failed { message: String },
}

/// Implemented by the app: the advance width in CSS px of one line of text
/// (no newlines) in `font`, a CSS font string such as
/// `"20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji"`, as a browser
/// canvas `measureText(text).width` would report it.
#[uniffi::export(with_foreign)]
pub trait TextMeasurer: Send + Sync {
    fn line_width(&self, text: String, font: String) -> f64;
}

/// Adapts the foreign measurer to the core trait, with upstream's per-character cache.
struct ForeignMeasurer {
    inner: Arc<dyn TextMeasurer>,
    cache: CharWidthCache,
}

impl CoreMeasurer for ForeignMeasurer {
    fn line_width(&self, text: &str, font: &str) -> f64 {
        self.inner.line_width(text.to_owned(), font.to_owned())
    }

    fn char_width_cache(&self) -> Option<&CharWidthCache> {
        Some(&self.cache)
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
        message: e.to_string(),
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
}

/// An open Excalidraw scene. All methods are thread-safe.
#[derive(uniffi::Object)]
pub struct ExcalidrawDocument {
    inner: Mutex<Inner>,
    measurer: ForeignMeasurer,
}

fn parse_object(text: &str) -> Result<serde_json::Map<String, Value>, ExcalidrawError> {
    match serde_json::from_str(text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(ExcalidrawError::InvalidJson {
            message: "expected a JSON object".into(),
        }),
        Err(e) => Err(ExcalidrawError::InvalidJson {
            message: e.to_string(),
        }),
    }
}

fn parse_array(text: &str) -> Result<Vec<Value>, ExcalidrawError> {
    match serde_json::from_str(text) {
        Ok(Value::Array(a)) => Ok(a),
        Ok(_) => Err(ExcalidrawError::InvalidJson {
            message: "expected a JSON array".into(),
        }),
        Err(e) => Err(ExcalidrawError::InvalidJson {
            message: e.to_string(),
        }),
    }
}

impl ExcalidrawDocument {
    fn with_scene(scene: Scene, env: Box<dyn Env + Send>, measurer: Arc<dyn TextMeasurer>) -> Self {
        Self {
            inner: Mutex::new(Inner {
                scene,
                env,
                container_cache: OriginalContainerCache::default(),
                gesture: None,
            }),
            measurer: ForeignMeasurer {
                inner: measurer,
                cache: CharWidthCache::new(),
            },
        }
    }
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// An empty scene.
    #[uniffi::constructor]
    pub fn new_empty(measurer: Arc<dyn TextMeasurer>) -> Self {
        Self::with_scene(Scene::default(), Box::new(SystemEnv::default()), measurer)
    }

    /// Open a `.excalidraw` (JSON), `.excalidraw.png` or `.excalidraw.svg`
    /// file and normalize it exactly as excalidraw.com does when loading a
    /// file (`restoreElements` with binding repair, `restoreAppState`).
    #[uniffi::constructor]
    pub fn open(bytes: Vec<u8>, measurer: Arc<dyn TextMeasurer>) -> Result<Self, ExcalidrawError> {
        let mut env: Box<dyn Env + Send> = Box::new(SystemEnv::default());
        let fm = ForeignMeasurer {
            inner: measurer,
            cache: CharWidthCache::new(),
        };
        let scene = load_scene(&bytes, None, RestoreOptions::default(), &fm, env.as_mut())
            .map_err(|e| ExcalidrawError::InvalidFile {
                message: e.to_string(),
            })?;
        Ok(Self {
            inner: Mutex::new(Inner {
                scene,
                env,
                container_cache: OriginalContainerCache::default(),
                gesture: None,
            }),
            measurer: fm,
        })
    }

    /// Serialize as a `.excalidraw` file. Keep deleted elements when the
    /// result will be merged with another copy of the scene.
    pub fn to_json(&self, include_deleted: bool) -> String {
        self.inner
            .lock()
            .unwrap()
            .scene
            .to_json_string(include_deleted)
    }

    /// Ids of all elements in z-order (deleted ones included).
    pub fn element_ids(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .scene
            .elements
            .iter()
            .map(|e| e.id.clone())
            .collect()
    }

    /// All elements as a JSON array, in z-order.
    pub fn elements_json(&self, include_deleted: bool) -> String {
        let inner = self.inner.lock().unwrap();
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
        let inner = self.inner.lock().unwrap();
        inner.scene.get(&id).map(|e| stringify(&e.to_json(), 0))
    }

    /// Low-level: apply a partial update exactly like upstream's
    /// `mutateElement`, without derived updates (bound text, arrows). Returns
    /// whether anything changed. Prefer the specific operations for edits a
    /// user makes.
    pub fn update_element(
        &self,
        id: String,
        updates_json: String,
    ) -> Result<bool, ExcalidrawError> {
        let updates = parse_object(&updates_json)?;
        let mut guard = self.inner.lock().unwrap();
        let Inner { scene, env, .. } = &mut *guard;
        let el = scene
            .get_mut(&id)
            .ok_or(ExcalidrawError::NoSuchElement { id: id.clone() })?;
        mutate_element_json(el, env.as_mut(), &updates).map_err(|e| ExcalidrawError::InvalidJson {
            message: e.to_string(),
        })
    }

    /// Move elements by (dx, dy) the way dragging a selection does on the
    /// web: bound text follows, bound arrows are updated, arrows dragged
    /// without their targets are unbound, frames move their children.
    pub fn move_elements(&self, ids: Vec<String>, dx: f64, dy: f64) {
        let mut guard = self.inner.lock().unwrap();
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

    /// Merge another copy of this scene (e.g. from a sync service or a
    /// collaborator), as `reconcileElements` does in collaboration. Remote
    /// elements are restored first, as upstream's collab client does.
    pub fn reconcile(&self, remote_elements_json: String) -> Result<(), ExcalidrawError> {
        let raw = parse_array(&remote_elements_json)?;
        let mut guard = self.inner.lock().unwrap();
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
                    message: e.to_string(),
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
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
        let Inner { scene, env, .. } = &mut *guard;
        let state = selection(&ids, &scene.elements);
        Ok(action_group(&mut scene.elements, &state, env.as_mut())
            .map_err(failed)?
            .and_then(|r| r.new_group_id))
    }

    /// Ungroup the outermost groups of the given elements. Returns changed ids.
    pub fn ungroup(&self, ids: Vec<String>) -> Result<Vec<String>, ExcalidrawError> {
        let mut guard = self.inner.lock().unwrap();
        let Inner { scene, env, .. } = &mut *guard;
        let state = selection(&ids, &scene.elements);
        Ok(action_ungroup(&mut scene.elements, &state, env.as_mut())
            .map_err(failed)?
            .changed_ids)
    }

    /// Copy elements in the web app's clipboard format, so they can be pasted
    /// into excalidraw.com and back.
    pub fn copy(&self, ids: Vec<String>) -> String {
        let inner = self.inner.lock().unwrap();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        inner.scene.clipboard_json(&refs)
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
                message: e.to_string(),
            })?;
        let pasted = v.get("elements").and_then(Value::as_array).cloned().ok_or(
            ExcalidrawError::InvalidJson {
                message: "no elements".into(),
            },
        )?;
        let mut guard = self.inner.lock().unwrap();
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
                message: e.to_string(),
            })?
        };
        let property = Property::from_action(&action, &value).map_err(failed)?;
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
        let Inner { scene, env, .. } = &mut *guard;
        unbind_arrow_end(&mut scene.elements, &arrow_id, end.into(), env.as_mut())
    }

    /// Start a resize/rotate gesture on elements (pointer down on a handle).
    pub fn begin_transform(&self, ids: Vec<String>) {
        let mut guard = self.inner.lock().unwrap();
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
        let mut guard = self.inner.lock().unwrap();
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

    /// End the current resize/rotate gesture.
    pub fn end_transform(&self) {
        self.inner.lock().unwrap().gesture = None;
    }
}
