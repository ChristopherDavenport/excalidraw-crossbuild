//! Excalidraw libraries (`.excalidrawlib`): loading, saving, adding the
//! selection to a library and inserting library items into the scene, as
//! the web app's library menu does. See `excalidraw_crossbuild_core::library`.
//!
//! Storing the library (upstream's `Library` and its persistence adapters)
//! is the app's: it keeps an [`ExcalidrawLibrary`] and saves
//! [`ExcalidrawLibrary::to_json`] where it likes.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use excalidraw_crossbuild_core::env::{Env, SystemEnv};
use excalidraw_crossbuild_core::history::CaptureUpdateAction;
use excalidraw_crossbuild_core::library::{
    add_to_library, get_library_items_hash, insert_library_items, merge_library_items,
    parse_library_json, serialize_library_as_json, LibraryError, LibraryItem,
};

use excalidraw_crossbuild_core::render::export::{
    export_to_canvas, export_to_svg, CanvasBackground, ExportConfig,
};
use serde_json::Value;

use crate::export::CanvasExport;
use crate::{
    action_state, failed, Capture, ExcalidrawDocument, ExcalidrawError, Inner, Measurer,
    TextMeasurer,
};

impl From<LibraryError> for ExcalidrawError {
    fn from(e: LibraryError) -> Self {
        match e {
            LibraryError::InvalidJson(reason) => ExcalidrawError::InvalidJson { reason },
            LibraryError::InvalidLibrary => ExcalidrawError::InvalidFile {
                reason: e.to_string(),
            },
            LibraryError::DisabledType(_) | LibraryError::NothingSelected => failed(e),
        }
    }
}

/// A library item as the app lists it (`LibraryItem` without its
/// elements).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LibraryItemInfo {
    pub id: String,
    /// The name the user gave the item, if any.
    pub name: Option<String>,
    /// `"unpublished"` (made by the user) or `"published"` (from the public
    /// library).
    pub status: String,
    /// When the item was made, in epoch milliseconds.
    pub created: i64,
    pub element_count: u32,
}

impl From<&LibraryItem> for LibraryItemInfo {
    fn from(item: &LibraryItem) -> Self {
        Self {
            id: item.id(),
            name: item.name().map(str::to_owned),
            status: item.status().unwrap_or_default().to_owned(),
            created: item.created().unwrap_or(0.0) as i64,
            element_count: item.elements.len() as u32,
        }
    }
}

/// A library: an ordered list of items, newest first. All methods are
/// thread-safe.
#[derive(uniffi::Object)]
pub struct ExcalidrawLibrary {
    items: Mutex<Vec<LibraryItem>>,
}

impl ExcalidrawLibrary {
    fn lock(&self) -> MutexGuard<'_, Vec<LibraryItem>> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A copy of the items, taken without holding the lock afterwards (so
    /// `merge(self)` and a document's calls never hold two locks).
    fn snapshot(&self) -> Vec<LibraryItem> {
        self.lock().clone()
    }
}

impl ExcalidrawLibrary {
    /// An item's elements as JSON, `None` if there is no such item.
    fn item_elements(&self, id: &str) -> Option<Vec<Value>> {
        let items = self.lock();
        let item = items.iter().find(|item| item.id() == id)?;
        Some(item.elements.iter().map(|e| e.to_json()).collect())
    }
}

/// The export options of `exportLibraryItemToSvg`
/// (`hooks/useLibraryItemSvg.ts`): `canvasBackgroundColor: false`, no
/// files, no app state (so the default padding and scale).
fn library_preview_config(dark: bool, env: &mut SystemEnv) -> ExportConfig {
    ExportConfig {
        dark,
        canvas_background_color: CanvasBackground::Transparent,
        skip_inlining_fonts: true,
        now_ms: env.now_ms() as f64,
        ..ExportConfig::default()
    }
}

/// `exportedSvg.querySelector(".style-fonts")?.remove()`.
fn remove_style_fonts(svg: &str) -> String {
    let Some(start) = svg.find("<style class=\"style-fonts\">") else {
        return svg.to_owned();
    };
    let Some(len) = svg[start..].find("</style>") else {
        return svg.to_owned();
    };
    let end = start + len + "</style>".len();
    format!("{}{}", &svg[..start], &svg[end..])
}

#[uniffi::export]
impl ExcalidrawLibrary {
    /// An empty library.
    #[uniffi::constructor]
    pub fn new_empty() -> Self {
        Self {
            items: Mutex::new(Vec::new()),
        }
    }

    /// Load a `.excalidrawlib` file, version 2 (`libraryItems`) or 1
    /// (`library`), and restore its items as the web app does
    /// (`parseLibraryJSON`): legacy items are migrated, missing ids, statuses
    /// and creation times filled in (items without a status get
    /// `default_status`), and items left without elements dropped. Text is
    /// measured with the bundled fonts unless `measurer` is given.
    #[uniffi::constructor(default(default_status = "unpublished", measurer = None))]
    pub fn from_json(
        json: String,
        default_status: String,
        measurer: Option<Arc<dyn TextMeasurer>>,
    ) -> Result<Self, ExcalidrawError> {
        let m = Measurer::new(measurer);
        let mut env = SystemEnv::default();
        let items = m.run(|| Ok(parse_library_json(&json, &default_status, &m, &mut env)?))?;
        Ok(Self {
            items: Mutex::new(items),
        })
    }

    /// The library as a `.excalidrawlib` file (version 2), as the web app
    /// saves it (`serializeLibraryAsJSON`).
    pub fn to_json(&self) -> String {
        serialize_library_as_json(&self.lock(), None)
    }

    /// The items, in order.
    pub fn items(&self) -> Vec<LibraryItemInfo> {
        self.lock().iter().map(LibraryItemInfo::from).collect()
    }

    /// The elements of an item as a JSON array, `None` if there is no such
    /// item (e.g. to draw its preview).
    pub fn item_elements_json(&self, id: String) -> Option<String> {
        let items = self.lock();
        let item = items.iter().find(|item| item.id() == id)?;
        let elements: Vec<_> = item.elements.iter().map(|e| e.to_json()).collect();
        Some(excalidraw_crossbuild_core::json::stringify(
            &serde_json::Value::Array(elements),
            0,
        ))
    }

    /// An item's preview as an SVG string, as the web app's library menu
    /// draws it (`exportLibraryItemToSvg` in `hooks/useLibraryItemSvg.ts`):
    /// `exportScene` of the item's elements with no files,
    /// `skipInliningFonts` and no background (`canvasBackgroundColor:
    /// false`), then the `<style class="style-fonts">` element removed, as
    /// upstream does before caching it. `None` if there is no such item.
    /// Text is measured with the bundled fonts unless `measurer` is given.
    ///
    /// DEVIATION: upstream always exports in the light theme and lets CSS
    /// (`filter: var(--theme-filter)`) darken it in dark mode; `dark`
    /// instead exports with `theme: "dark"`, for apps without CSS filters.
    /// Pass `false` and filter yourself to match upstream exactly.
    #[uniffi::method(default(dark = false, measurer = None))]
    pub fn item_svg(
        &self,
        id: String,
        dark: bool,
        measurer: Option<Arc<dyn TextMeasurer>>,
    ) -> Result<Option<String>, ExcalidrawError> {
        let Some(elements) = self.item_elements(&id) else {
            return Ok(None);
        };
        let m = Measurer::new(measurer);
        let mut env = SystemEnv::default();
        let config = library_preview_config(dark, &mut env);
        let svg = m.run(|| {
            Ok(export_to_svg(
                &elements,
                &serde_json::Map::new(),
                &serde_json::Map::new(),
                &config,
                &m,
                &mut env,
            )
            .to_svg_string())
        })?;
        Ok(Some(remove_style_fonts(&svg)))
    }

    /// An item's preview to draw with a native renderer: the same picture as
    /// [`ExcalidrawLibrary::item_svg`] (same options), as a bitmap export
    /// (`exportToCanvas`): `width` × `height` pixels, no background (`None`),
    /// and the display list in scene coordinates, offset by `scrollX`,
    /// `scrollY`. Scale it to the thumbnail's size. `None` if there is no
    /// such item.
    #[uniffi::method(default(dark = false, measurer = None))]
    pub fn item_canvas_export(
        &self,
        id: String,
        dark: bool,
        measurer: Option<Arc<dyn TextMeasurer>>,
    ) -> Result<Option<CanvasExport>, ExcalidrawError> {
        let Some(elements) = self.item_elements(&id) else {
            return Ok(None);
        };
        let m = Measurer::new(measurer);
        let mut env = SystemEnv::default();
        let config = library_preview_config(dark, &mut env);
        let export = m.run(|| {
            Ok(export_to_canvas(
                &elements,
                &serde_json::Map::new(),
                &config,
                &m,
                &mut env,
            ))
        })?;
        Ok(Some(export.into()))
    }

    /// Remove the items with these ids. Returns how many were removed.
    pub fn remove_items(&self, ids: Vec<String>) -> u32 {
        let mut items = self.lock();
        let before = items.len();
        items.retain(|item| !ids.contains(&item.id()));
        (before - items.len()) as u32
    }

    /// Name an item (`None` removes the name), as the library menu's rename.
    pub fn set_item_name(&self, id: String, name: Option<String>) -> Result<(), ExcalidrawError> {
        let mut items = self.lock();
        let item = items
            .iter_mut()
            .find(|item| item.id() == id)
            .ok_or_else(|| failed(format!("no library item with id {id}")))?;
        item.set_name(name.as_deref());
        Ok(())
    }

    /// Merge another library into this one, as importing a library file
    /// does (`mergeLibraryItems`): the other library's items this one
    /// doesn't have (same elements, by id and `versionNonce`) go first.
    pub fn merge(&self, other: Arc<ExcalidrawLibrary>) {
        let other_items = other.snapshot();
        let mut items = self.lock();
        *items = merge_library_items(&items, &other_items);
    }

    /// `getLibraryItemsHash`: changes when an item is added, removed,
    /// renamed or its elements change, not when items are reordered. The
    /// web app compares it to skip saving an unchanged library.
    pub fn hash(&self) -> u32 {
        get_library_items_hash(&self.lock())
    }
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// Add elements (`ids` default to the selection) to the library as a new
    /// item, first in the list, as the web app's "Add to library"
    /// (`actionAddToLibrary`): the item holds copies of the elements with
    /// their labels and frames' children. Fails, changing nothing, when they
    /// include an image, embeddable or iframe, or when nothing is selected.
    /// The scene doesn't change. Returns the new item's id.
    #[uniffi::method(default(ids = None))]
    pub fn add_to_library(
        &self,
        library: Arc<ExcalidrawLibrary>,
        ids: Option<Vec<String>>,
    ) -> Result<String, ExcalidrawError> {
        let mut inner = self.lock();
        let Inner {
            scene,
            env,
            selection,
            ..
        } = &mut *inner;
        let state = action_state(ids.as_deref(), selection, &scene.elements);
        let mut items = library.lock();
        Ok(add_to_library(
            &mut items,
            &scene.elements,
            &state.selected_element_ids,
            env.as_mut(),
        )?)
    }

    /// Insert library items into the scene as clicking them in the web
    /// app's library menu does: each item gets new ids (bindings and groups
    /// stay within it), the items are laid out on a square grid centred on
    /// scene coordinates (x, y) (the app passes the viewport's centre), and
    /// they join the frame under that point. One undo step. The inserted
    /// elements become the selection (frames' children excepted) and the
    /// selection tool becomes active. Items go in the library's order,
    /// whatever the order of `item_ids`. Returns the new ids.
    pub fn insert_library_items(
        &self,
        library: Arc<ExcalidrawLibrary>,
        item_ids: Vec<String>,
        x: f64,
        y: f64,
    ) -> Result<Vec<String>, ExcalidrawError> {
        let all = library.snapshot();
        if let Some(missing) = item_ids
            .iter()
            .find(|id| !all.iter().any(|i| &i.id() == *id))
        {
            return Err(failed(format!("no library item with id {missing}")));
        }
        // the drop handler's `allLibraryItems.filter(item => itemIds.includes(item.id))`
        let chosen: Vec<&LibraryItem> = all.iter().filter(|i| item_ids.contains(&i.id())).collect();
        if chosen.is_empty() {
            return Ok(Vec::new());
        }

        let mut guard = self.edit_measuring(Capture::Now(CaptureUpdateAction::Immediately));
        let grid_size = guard.effective_grid_size();
        let ctx = guard.hit_test_context();
        let new_ids = {
            let Inner { scene, env, .. } = &mut *guard;
            insert_library_items(
                &mut scene.elements,
                &chosen,
                x,
                y,
                grid_size,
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
}
