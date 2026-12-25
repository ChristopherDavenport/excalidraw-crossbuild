//! `.excalidraw` files: the top-level document around the elements.
//!
//! See `serializeAsJSON` in `packages/excalidraw/data/json.ts`.

use serde_json::Value;

use crate::env::Env;
use crate::json::stringify;
use crate::model::{Element, ElementData, JsonMap};

/// `Scene.triggerUpdate()` (`packages/element/src/Scene.ts`): upstream draws
/// a new `sceneNonce` for its renderers on every scene update. We keep no
/// nonce, but make the draw so that the seeds and version nonces drawn
/// after it come out as upstream's do.
pub fn trigger_update(env: &mut dyn Env) {
    let _ = env.random_integer();
}

pub const EXPORT_TYPE_EXCALIDRAW: &str = "excalidraw";
pub const EXPORT_TYPE_CLIPBOARD: &str = "excalidraw/clipboard";
pub const SCENE_VERSION: i64 = 2;
pub const MIME_EXCALIDRAW: &str = "application/vnd.excalidraw+json";
pub const DEFAULT_SOURCE: &str = "https://excalidraw.com";

/// appState keys that `cleanAppStateForExport` keeps (`export: true` in
/// `APP_STATE_STORAGE_CONF`, `packages/excalidraw/appState.ts`).
pub const EXPORTED_APP_STATE_KEYS: &[&str] = &[
    "gridSize",
    "gridStep",
    "gridModeEnabled",
    "viewBackgroundColor",
    "lockedMultiSelections",
];

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not an Excalidraw scene: {0}")]
    NotExcalidraw(String),
    #[error(transparent)]
    Decode(#[from] crate::model::DecodeError),
}

/// A scene file as read from disk, before normalization. Elements are still
/// raw JSON: pass this to [`crate::restore::restore`] to get a [`Scene`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawScene {
    pub kind: Option<String>,
    pub version: Option<i64>,
    pub source: Option<String>,
    pub elements: Vec<Value>,
    pub app_state: JsonMap,
    pub files: JsonMap,
}

impl RawScene {
    /// Parse `.excalidraw` JSON or the clipboard format. Mirrors the checks in
    /// `isValidExcalidrawData` (`data/json.ts`): a JSON object of type
    /// `excalidraw` (or a legacy file with no type) holding an `elements` array.
    pub fn parse(text: &str) -> Result<RawScene, FileError> {
        let value: Value = serde_json::from_str(text)?;
        Self::from_value(value)
    }

    pub fn from_value(value: Value) -> Result<RawScene, FileError> {
        let Value::Object(mut m) = value else {
            return Err(FileError::NotExcalidraw(
                "top level is not an object".into(),
            ));
        };
        let kind = m.get("type").and_then(Value::as_str).map(str::to_owned);
        match kind.as_deref() {
            None
            | Some(EXPORT_TYPE_EXCALIDRAW)
            | Some(EXPORT_TYPE_CLIPBOARD)
            | Some("excalidraw-api/clipboard") => {}
            Some(other) => return Err(FileError::NotExcalidraw(format!("type {other:?}"))),
        }
        let elements = match m.shift_remove("elements") {
            Some(Value::Array(a)) => a,
            None if kind.is_some() => Vec::new(),
            _ => return Err(FileError::NotExcalidraw("missing elements array".into())),
        };
        let take_map = |v: Option<Value>| match v {
            Some(Value::Object(o)) => o,
            _ => JsonMap::new(),
        };
        Ok(RawScene {
            version: m.get("version").and_then(Value::as_i64),
            source: m.get("source").and_then(Value::as_str).map(str::to_owned),
            app_state: take_map(m.shift_remove("appState")),
            files: take_map(m.shift_remove("files")),
            kind,
            elements,
        })
    }
}

/// A normalized scene: elements in z-order (array order), the persisted part
/// of `appState`, and binary files keyed by file id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub elements: Vec<Element>,
    pub app_state: JsonMap,
    /// `fileId -> {mimeType, id, dataURL, created, lastRetrieved?, version?}`.
    pub files: JsonMap,
    pub source: Option<String>,
}

impl Scene {
    pub fn get(&self, id: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Element> {
        self.elements.iter_mut().find(|e| e.id == id)
    }

    pub fn position(&self, id: &str) -> Option<usize> {
        self.elements.iter().position(|e| e.id == id)
    }

    /// Elements that are not deleted, in z-order.
    pub fn visible(&self) -> impl Iterator<Item = &Element> {
        self.elements.iter().filter(|e| !e.is_deleted)
    }

    /// Serialize like `serializeAsJSON(elements, appState, files, "local")`.
    ///
    /// With `include_deleted = false`, deleted elements (tombstones) are
    /// dropped, as when saving a file; keep them when the output will be
    /// reconciled with another copy of the scene.
    pub fn to_json_string(&self, include_deleted: bool) -> String {
        stringify(&self.to_json_value(include_deleted), 2)
    }

    pub fn to_json_value(&self, include_deleted: bool) -> Value {
        let elements: Vec<&Element> = self
            .elements
            .iter()
            .filter(|e| include_deleted || !e.is_deleted)
            .collect();

        let mut app_state = JsonMap::new();
        for key in EXPORTED_APP_STATE_KEYS {
            if let Some(v) = self.app_state.get(*key) {
                app_state.insert((*key).to_owned(), v.clone());
            }
        }

        // filterOutDeletedFiles
        let mut files = JsonMap::new();
        for el in &elements {
            if el.is_deleted {
                continue;
            }
            if let ElementData::Image(img) = &el.data {
                if let Some(fid) = &img.file_id {
                    if let Some(f) = self.files.get(fid) {
                        files.insert(fid.clone(), f.clone());
                    }
                }
            }
        }

        let mut m = JsonMap::new();
        m.insert("type".into(), Value::String(EXPORT_TYPE_EXCALIDRAW.into()));
        m.insert("version".into(), Value::from(SCENE_VERSION));
        m.insert(
            "source".into(),
            Value::String(self.source.clone().unwrap_or_else(|| DEFAULT_SOURCE.into())),
        );
        m.insert(
            "elements".into(),
            Value::Array(elements.iter().map(|e| e.to_json()).collect()),
        );
        m.insert("appState".into(), Value::Object(app_state));
        m.insert("files".into(), Value::Object(files));
        Value::Object(m)
    }

    /// `serializeAsClipboardJSON({ elements, files })` (`clipboard.ts`) for
    /// the elements at `positions`, in that order (as `getSelectedElements`
    /// returns them; see `actions::selection::get_selected_elements`).
    /// Compact, no appState; `files` holds the copied images' files.
    ///
    /// Elements keep their `frameId` even when their frame isn't copied:
    /// upstream's branch that clears it looks the frame up among the copied
    /// elements only, so it never runs.
    pub fn clipboard_json(&self, positions: &[usize]) -> String {
        clipboard_json(&self.elements, &self.files, positions)
    }
}

/// [`Scene::clipboard_json`] over `elements` and their scene's `files`.
pub fn clipboard_json(elements: &[Element], files: &JsonMap, positions: &[usize]) -> String {
    let mut copied_files = JsonMap::new();
    let copied: Vec<Value> = positions
        .iter()
        .filter_map(|&i| elements.get(i))
        .map(|e| {
            if let ElementData::Image(img) = &e.data {
                if let Some(fid) = &img.file_id {
                    if let Some(f) = files.get(fid) {
                        copied_files.insert(fid.clone(), f.clone());
                    }
                }
            }
            e.to_json()
        })
        .collect();
    let mut m = JsonMap::new();
    m.insert("type".into(), Value::String(EXPORT_TYPE_CLIPBOARD.into()));
    m.insert("elements".into(), Value::Array(copied));
    m.insert("files".into(), Value::Object(copied_files));
    stringify(&Value::Object(m), 0)
}
