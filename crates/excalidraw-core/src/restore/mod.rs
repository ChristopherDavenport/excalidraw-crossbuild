//! Normalization of scenes from the wild. Port of
//! `packages/excalidraw/data/restore.ts`.
//!
//! [`restore_elements`] migrates raw element JSON (legacy properties, missing
//! fields, invalid points, v1 bindings, ...) into [`Element`]s, gives
//! duplicate ids fresh ones, assigns fractional indices and, by default,
//! repairs bindings between containers, bound text, arrows and frames.
//! [`restore`] and [`load_scene`] do what loading a file does
//! (`loadSceneOrLibraryFromBlob`, `data/blob.ts`).
//!
//! Version bumps (and so `versionNonce` draws) happen in upstream's order:
//! per element while restoring (empty text, invisibly small elements, sticky
//! note normalization), then `syncInvalidIndices`, then `syncMovedIndices`
//! for bound text that had to move behind its container.

mod app_state;
mod element;
mod js;
mod legacy_binding;
mod link;
mod repair;

use std::collections::{HashMap, HashSet};

use serde_json::Value;

pub use crate::geometry::binding::normalize_fixed_point;
pub use crate::reconcile::bump_element_versions;
pub use app_state::{
    clean_app_state_for_export, get_normalized_grid_size, get_normalized_grid_step,
    restore_app_state, DEFAULT_GRID_SIZE, DEFAULT_GRID_STEP, DEFAULT_VIEW_BACKGROUND_COLOR,
};
pub use element::{normalize_fixed_point_value, MAX_LINEAR_PX};
pub use link::{normalize_link, sanitize_url};

use crate::embed::{self, EmbedError};
use crate::env::Env;
use crate::fractional_index::sync_invalid_indices;
use crate::model::{Element, JsonMap};
use crate::mutate::bump_version;
use crate::scene::{FileError, RawScene, Scene};
use crate::text::measurements::TextMeasurer;

/// Options of `restoreElements`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestoreOptions {
    /// Re-measure text (and refit sticky notes) instead of trusting the
    /// stored dimensions.
    pub refresh_dimensions: bool,
    /// Repair container / bound text / arrow / frame references.
    pub repair_bindings: bool,
    /// Mark empty text and zero-size elements as deleted.
    pub delete_invisible_elements: bool,
}

impl Default for RestoreOptions {
    /// What loading a file passes (`loadSceneOrLibraryFromBlob`, `data/blob.ts`).
    fn default() -> Self {
        Self {
            refresh_dimensions: false,
            repair_bindings: true,
            delete_invisible_elements: true,
        }
    }
}

impl RestoreOptions {
    /// `restoreElements(elements, local)` with no options: no repair, no
    /// deletion of invisible elements (collab, library items).
    pub fn none() -> Self {
        Self {
            refresh_dimensions: false,
            repair_bindings: false,
            delete_invisible_elements: false,
        }
    }
}

/// `restoreElements(targetElements, existingElements, opts)`.
///
/// `existing_elements` (the scene currently open) give context: legacy arrow
/// bindings may point at them, and an element deleted for being invisibly
/// small gets a version above its local copy's.
///
/// Elements that are not JSON objects, `selection` elements and elements of
/// unknown types are dropped.
pub fn restore_elements(
    target_elements: &[Value],
    existing_elements: Option<&[Element]>,
    opts: RestoreOptions,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Vec<Element> {
    // used to detect duplicate top-level element ids
    let mut existing_ids: HashSet<String> = HashSet::new();
    let target_elements_map: HashMap<String, &JsonMap> = target_elements
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|o| Some((o.get("id")?.as_str()?.to_owned(), o)))
        .collect();
    let existing_elements_map: Option<HashMap<String, &Element>> =
        existing_elements.map(|els| els.iter().map(|e| (e.id.clone(), e)).collect());
    let ctx = element::BindingContext {
        target: &target_elements_map,
        target_elements: std::cell::OnceCell::new(),
        target_raw: target_elements,
        existing: existing_elements,
    };

    let mut restored: Vec<Element> = Vec::with_capacity(target_elements.len());
    for raw in target_elements {
        // filtering out selection, which is legacy, no longer kept in
        // elements, and causing issues if retained
        if raw.get("type").and_then(Value::as_str) == Some("selection") {
            continue;
        }
        let Some(mut migrated) =
            element::restore_element(raw, &ctx, opts.delete_invisible_elements, env)
        else {
            continue;
        };
        let local_element = raw
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| existing_elements_map.as_ref()?.get(id));

        if opts.delete_invisible_elements && element::is_invisibly_small_element(raw) {
            bump_version(&mut migrated, env, local_element.map(|l| l.version));
            migrated.is_deleted = true;
        }

        if existing_ids.contains(&migrated.id) {
            migrated.id = env.random_id();
        }
        existing_ids.insert(migrated.id.clone());

        restored.push(migrated);
    }

    // DEVIATION: upstream throws if no valid index can be generated; we keep
    // the indices as they are.
    let _ = sync_invalid_indices(&mut restored, env);

    if opts.repair_bindings {
        repair::repair_bindings(&mut restored, opts.refresh_dimensions, m, env);
    }
    restored
}

/// Restore a scene file: elements (see [`restore_elements`]) and the
/// persisted part of `appState` ([`restore_app_state`]); `files` pass through.
///
/// `local_elements`: the scene currently open, if the file replaces it.
pub fn restore(
    raw: RawScene,
    local_elements: Option<&[Element]>,
    opts: RestoreOptions,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Scene {
    let elements = restore_elements(&raw.elements, local_elements, opts, m, env);
    Scene {
        elements,
        app_state: restore_app_state(&raw.app_state),
        files: raw.files,
        source: raw.source,
    }
}

/// Why [`load_scene`] failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// Not JSON, PNG or SVG, or an image without an embedded scene.
    #[error(transparent)]
    Embed(#[from] EmbedError),
    /// Not an Excalidraw scene.
    #[error(transparent)]
    File(#[from] FileError),
}

/// Load a `.excalidraw` (JSON), `.excalidraw.png` or `.excalidraw.svg` file
/// and restore it as `loadFromBlob` (`data/blob.ts`) does.
pub fn load_scene(
    bytes: &[u8],
    local_elements: Option<&[Element]>,
    opts: RestoreOptions,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<Scene, LoadError> {
    let text = embed::detect_and_extract(bytes)?;
    let raw = RawScene::parse(&text)?;
    Ok(restore(raw, local_elements, opts, m, env))
}

/// A restored library item: its non-deleted elements and its other
/// properties (`id`, `status`, `created`, `name`, ...).
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryItem {
    pub elements: Vec<Element>,
    pub props: JsonMap,
}

/// `restoreLibraryItems(libraryItems, defaultStatus)`: migrates legacy
/// items (bare element arrays) and drops items left without elements.
pub fn restore_library_items(
    library_items: &[Value],
    default_status: &str,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Vec<LibraryItem> {
    let mut restored_items = Vec::new();
    for item in library_items {
        let (elements, props) = if let Value::Array(elements) = item {
            // migrate older libraries
            let mut props = JsonMap::new();
            props.insert("status".into(), Value::String(default_status.to_owned()));
            props.insert("id".into(), Value::String(env.random_id()));
            props.insert("created".into(), Value::from(env.now_ms()));
            (elements.clone(), props)
        } else {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let mut props = obj.clone();
            let elements = match props.shift_remove("elements") {
                Some(Value::Array(a)) => a,
                _ => Vec::new(),
            };
            let truthy = |k: &str, p: &JsonMap| js::truthy(p.get(k));
            if !truthy("id", &props) {
                props.insert("id".into(), Value::String(env.random_id()));
            }
            if !truthy("status", &props) {
                props.insert("status".into(), Value::String(default_status.to_owned()));
            }
            if !truthy("created", &props) {
                props.insert("created".into(), Value::from(env.now_ms()));
            }
            (elements, props)
        };
        // restoreLibraryItem
        let elements: Vec<Element> =
            restore_elements(&elements, None, RestoreOptions::none(), m, env)
                .into_iter()
                .filter(|e| !e.is_deleted)
                .collect();
        if !elements.is_empty() {
            restored_items.push(LibraryItem { elements, props });
        }
    }
    restored_items
}
