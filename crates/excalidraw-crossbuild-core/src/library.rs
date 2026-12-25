//! Excalidraw libraries (`.excalidrawlib`): loading, restoring, saving,
//! merging and inserting library items, as the web app does.
//!
//! Ports of:
//! - `packages/excalidraw/data/validate.ts`: `isValidLibrary`;
//! - `packages/excalidraw/data/blob.ts`: `parseLibraryJSON`;
//! - `packages/excalidraw/data/restore.ts`: `restoreLibraryItem`,
//!   `restoreLibraryItems`;
//! - `packages/excalidraw/data/json.ts`: `serializeLibraryAsJSON`;
//! - `packages/excalidraw/data/library.ts`: `isUniqueItem`,
//!   `mergeLibraryItems`, `getLibraryItemHash`, `getLibraryItemsHash`,
//!   `distributeLibraryItemsOnSquareGrid`;
//! - `packages/excalidraw/actions/actionAddToLibrary.ts`: the new item;
//! - inserting items from the library menu: `LibraryMenuItems`'
//!   `getInsertedElements` (each item duplicated on its own, #6465), then
//!   `App.onInsertElements` → `App.addElementsFromPasteOrLibrary`.
//!
//! The library's storage (`Library`, its persistence adapters and update
//! queue) is the app's: here a library is a `Vec<LibraryItem>`.

use std::cmp::Ordering;

use serde_json::Value;

use crate::actions::duplicate::{duplicate_elements, DuplicateKind, DuplicateOptions};
use crate::actions::insert::{paste_elements_with_context, PasteOptions};
use crate::actions::selection::{get_selected_elements, SelectedElementsOpts};
use crate::env::Env;
use crate::fractional_index::OrderKeyError;
use crate::geometry::bounds::get_common_bounding_box;
use crate::geometry::frame::HitTestContext;
use crate::history::{hash_elements_version, hash_string};
use crate::json::stringify;
use crate::model::{Element, JsonMap};
use crate::restore::js;
use crate::restore::{restore_elements, RestoreOptions};
use crate::rough::jsmath;
use crate::scene::DEFAULT_SOURCE;
use crate::text::measurements::TextMeasurer;

/// `EXPORT_DATA_TYPES.excalidrawLibrary`.
pub const EXPORT_TYPE_LIBRARY: &str = "excalidrawlib";
/// `VERSIONS.excalidrawLibrary`: the version [`serialize_library_as_json`]
/// writes.
pub const LIBRARY_VERSION: i64 = 2;
/// `MIME_TYPES.excalidrawlib`.
pub const MIME_TYPE_LIBRARY: &str = "application/vnd.excalidrawlib+json";
/// `LIBRARY_DISABLED_TYPES` (`packages/common/src/constants.ts`): element
/// types that can't be added to a library.
pub const LIBRARY_DISABLED_TYPES: [&str; 3] = ["iframe", "embeddable", "image"];

/// `LibraryItem["status"]`: `"published"` items came from the public
/// library, `"unpublished"` ones were made by the user.
pub const STATUS_PUBLISHED: &str = "published";
pub const STATUS_UNPUBLISHED: &str = "unpublished";

/// Why a library could not be loaded or changed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LibraryError {
    /// `JSON.parse` threw.
    #[error("invalid JSON: {0}")]
    InvalidJson(String),
    /// `parseLibraryJSON`: not an `excalidrawlib` of version 1 or 2.
    #[error("Invalid library")]
    InvalidLibrary,
    /// `actionAddToLibrary`: the selection holds an element of a type in
    /// [`LIBRARY_DISABLED_TYPES`] (`errors.libraryElementTypeError.<type>`).
    #[error("elements of type {0} can't be added to the library")]
    DisabledType(String),
    /// Nothing to add.
    #[error("nothing selected")]
    NothingSelected,
}

/// A library item (`LibraryItem`, `packages/excalidraw/types.ts`): its
/// non-deleted elements and its other properties (`id`, `status`,
/// `created`, `name`, and whatever else the file had), in the order
/// upstream's object has them.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryItem {
    pub elements: Vec<Element>,
    /// Every property but `elements`, in key order.
    pub props: JsonMap,
    /// Where `elements` sits among the keys, so the item is written back in
    /// upstream's key order.
    pub elements_index: usize,
}

impl LibraryItem {
    /// An item with `props` in order and `elements` at `elements_index`.
    pub fn new(elements: Vec<Element>, props: JsonMap, elements_index: usize) -> Self {
        let elements_index = elements_index.min(props.len());
        Self {
            elements,
            props,
            elements_index,
        }
    }

    /// `item.id` (a string in any item restored by [`restore_library_items`],
    /// unless the file had a non-string id).
    pub fn id(&self) -> String {
        js_template_string(self.props.get("id"))
    }

    /// `item.status`.
    pub fn status(&self) -> Option<&str> {
        self.props.get("status").and_then(Value::as_str)
    }

    /// `item.created`, in epoch milliseconds.
    pub fn created(&self) -> Option<f64> {
        self.props.get("created").and_then(Value::as_f64)
    }

    /// `item.name`.
    pub fn name(&self) -> Option<&str> {
        self.props.get("name").and_then(Value::as_str)
    }

    /// Set (`Some`) or remove (`None`) `item.name`, as the library menu's
    /// rename does (`{...item, name}`).
    pub fn set_name(&mut self, name: Option<&str>) {
        match name {
            Some(name) => {
                self.props
                    .insert("name".into(), Value::String(name.to_owned()));
            }
            None => {
                if let Some(i) = self.props.keys().position(|k| k == "name") {
                    self.props.shift_remove("name");
                    if i < self.elements_index {
                        self.elements_index -= 1;
                    }
                }
            }
        }
    }

    /// The item as upstream's object, keys in order.
    pub fn to_json(&self) -> Value {
        let mut m = JsonMap::new();
        let elements = Value::Array(self.elements.iter().map(Element::to_json).collect());
        let mut elements = Some(elements);
        for (i, (k, v)) in self.props.iter().enumerate() {
            if i == self.elements_index {
                m.insert("elements".into(), elements.take().expect("once"));
            }
            m.insert(k.clone(), v.clone());
        }
        if let Some(elements) = elements {
            m.insert("elements".into(), elements);
        }
        Value::Object(m)
    }
}

/// `${value}` for a JSON value, as a template literal formats it.
fn js_template_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => jsmath::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| match v {
                Value::Null => String::new(),
                v => js_template_string(Some(v)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

/// `isValidLibrary(json)` (`data/validate.ts`): an object of type
/// `excalidrawlib`, version 1 or 2.
pub fn is_valid_library(json: &Value) -> bool {
    let Some(obj) = json.as_object() else {
        return false;
    };
    obj.get("type").and_then(Value::as_str) == Some(EXPORT_TYPE_LIBRARY)
        && matches!(obj.get("version").and_then(Value::as_f64), Some(v) if v == 1.0 || v == 2.0)
}

/// `parseLibraryJSON(json, defaultStatus = "unpublished")` (`data/blob.ts`):
/// parses a `.excalidrawlib` file, version 2 (`libraryItems`) or version 1
/// (`library`, a list of element lists), and restores its items
/// ([`restore_library_items`]).
pub fn parse_library_json(
    json: &str,
    default_status: &str,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<Vec<LibraryItem>, LibraryError> {
    let data: Value =
        serde_json::from_str(json).map_err(|e| LibraryError::InvalidJson(e.to_string()))?;
    if !is_valid_library(&data) {
        return Err(LibraryError::InvalidLibrary);
    }
    // `data.libraryItems || data.library`
    let library_items = match data.get("libraryItems") {
        v if js::truthy(v) => v,
        _ => data.get("library"),
    };
    match library_items {
        Some(Value::Array(items)) => Ok(restore_library_items(items, default_status, m, env)),
        v if !js::truthy(v) => Ok(Vec::new()),
        // DEVIATION: upstream iterates whatever is there: a string yields
        // (and drops) one item per character, other values throw a
        // TypeError. Both are rejected here.
        _ => Err(LibraryError::InvalidLibrary),
    }
}

/// `restoreLibraryItems(libraryItems, defaultStatus)` (`data/restore.ts`):
/// migrates legacy items (bare element lists) to
/// `{status, elements, id, created}`, gives other items a missing (falsy)
/// `id`, `status` and `created` in that order, restores their elements
/// (`restoreElements(elements, null)`) and drops those left without
/// non-deleted elements (`restoreLibraryItem`).
pub fn restore_library_items(
    library_items: &[Value],
    default_status: &str,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Vec<LibraryItem> {
    let mut restored_items = Vec::new();
    for item in library_items {
        let (elements, props, elements_index) = if let Value::Array(elements) = item {
            // migrate older libraries
            let mut props = JsonMap::new();
            props.insert("status".into(), Value::String(default_status.to_owned()));
            props.insert("id".into(), Value::String(env.random_id()));
            props.insert("created".into(), Value::from(env.now_ms()));
            (elements.clone(), props, 1)
        } else {
            // `{..._item}`: a primitive spreads to no keys (a string spreads
            // to its characters, but such an item has no elements and is
            // dropped below either way)
            let mut props = item.as_object().cloned().unwrap_or_default();
            let elements_index = props.keys().position(|k| k == "elements");
            // DEVIATION: `elements` that isn't an array (and is truthy)
            // makes upstream's `restoreElements` throw; it counts as no
            // elements here, so the item is dropped.
            let elements = match props.shift_remove("elements") {
                Some(Value::Array(a)) => a,
                _ => Vec::new(),
            };
            if !js::truthy(props.get("id")) {
                props.insert("id".into(), Value::String(env.random_id()));
            }
            if !js::truthy(props.get("status")) {
                props.insert("status".into(), Value::String(default_status.to_owned()));
            }
            if !js::truthy(props.get("created")) {
                props.insert("created".into(), Value::from(env.now_ms()));
            }
            // `{...libraryItem, elements}` appends `elements` if it wasn't there
            let elements_index = elements_index.unwrap_or(props.len());
            (elements, props, elements_index)
        };
        // restoreLibraryItem
        let elements: Vec<Element> =
            restore_elements(&elements, None, RestoreOptions::none(), m, env)
                .into_iter()
                .filter(|e| !e.is_deleted)
                .collect();
        if !elements.is_empty() {
            restored_items.push(LibraryItem::new(elements, props, elements_index));
        }
    }
    restored_items
}

/// `serializeLibraryAsJSON(libraryItems)` (`data/json.ts`): the
/// `.excalidrawlib` file, `JSON.stringify(data, null, 2)` of
/// `{type, version: 2, source, libraryItems}`. `source` is
/// `getExportSource()`, the page's origin on the web; `None` gives
/// [`DEFAULT_SOURCE`].
///
/// The file's and each item's keys are in upstream's order.
// DEVIATION: an element's keys are in `Element::to_json`'s order, as in a
// saved scene; upstream keeps the order its restore built, which follows the
// loaded file. The JSON values are the same.
pub fn serialize_library_as_json(library_items: &[LibraryItem], source: Option<&str>) -> String {
    let mut data = JsonMap::new();
    data.insert("type".into(), Value::String(EXPORT_TYPE_LIBRARY.into()));
    data.insert("version".into(), Value::from(LIBRARY_VERSION));
    data.insert(
        "source".into(),
        Value::String(source.unwrap_or(DEFAULT_SOURCE).to_owned()),
    );
    data.insert(
        "libraryItems".into(),
        Value::Array(library_items.iter().map(LibraryItem::to_json).collect()),
    );
    stringify(&Value::Object(data), 2)
}

/// `isUniqueItem(existingLibraryItems, targetLibraryItem)`
/// (`data/library.ts`): no existing item has the same elements (ids and
/// `versionNonce`s, in order).
pub fn is_unique_item(existing_library_items: &[LibraryItem], target: &LibraryItem) -> bool {
    !existing_library_items.iter().any(|library_item| {
        library_item.elements.len() == target.elements.len()
            && library_item
                .elements
                .iter()
                .zip(&target.elements)
                .all(|(a, b)| a.id == b.id && a.version_nonce == b.version_nonce)
    })
}

/// `mergeLibraryItems(localItems, otherItems)` (`data/library.ts`): the
/// items of `other_items` that `local_items` doesn't have
/// ([`is_unique_item`]) first, then `local_items`.
pub fn merge_library_items(
    local_items: &[LibraryItem],
    other_items: &[LibraryItem],
) -> Vec<LibraryItem> {
    let mut new_items: Vec<LibraryItem> = other_items
        .iter()
        .filter(|item| is_unique_item(local_items, item))
        .cloned()
        .collect();
    new_items.extend(local_items.iter().cloned());
    new_items
}

/// `getLibraryItemHash(item)` (`data/library.ts`):
/// `` `${id}:${name || ""}:${hashElementsVersion(elements)}` ``.
fn get_library_item_hash(item: &LibraryItem) -> String {
    let name = item.props.get("name");
    let name = if js::truthy(name) {
        js_template_string(name)
    } else {
        String::new()
    };
    format!(
        "{}:{}:{}",
        item.id(),
        name,
        hash_elements_version(item.elements.iter())
    )
}

/// `getLibraryItemsHash(items)` (`data/library.ts`): a djb2 hash of the
/// sorted item hashes, independent of the items' order. The web app
/// compares it to skip saving an unchanged library.
pub fn get_library_items_hash(items: &[LibraryItem]) -> u32 {
    let mut hashes: Vec<String> = items.iter().map(get_library_item_hash).collect();
    // `Array.prototype.sort`: by UTF-16 code units
    hashes.sort_by(|a, b| cmp_utf16(a, b));
    hash_string(&hashes.join(","))
}

fn cmp_utf16(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// `distributeLibraryItemsOnSquareGrid(libraryItems)` (`data/library.ts`):
/// the items' elements laid out on a grid of `ceil(sqrt(n))` columns, 50px
/// apart, each item centred in its cell (the cell is as wide as the widest
/// item of its column and as high as the highest of its row), the first
/// cell's top left at (0, 0).
///
/// Upstream spreads the elements with new `x`/`y` (`{...element, x, y}`),
/// without a version bump, so neither is there one here.
pub fn distribute_library_items_on_square_grid(library_items: &[LibraryItem]) -> Vec<Element> {
    let element_lists: Vec<&[Element]> = library_items
        .iter()
        .map(|i| i.elements.as_slice())
        .collect();
    distribute_on_square_grid(&element_lists)
}

/// [`distribute_library_items_on_square_grid`] over the items' elements.
fn distribute_on_square_grid(items: &[&[Element]]) -> Vec<Element> {
    const PADDING: f64 = 50.0;
    if items.is_empty() {
        return Vec::new();
    }
    let items_per_row = (items.len() as f64).sqrt().ceil() as usize;
    let boxes: Vec<_> = items.iter().map(|e| get_common_bounding_box(e)).collect();

    let get_max_height_per_row = |row: usize| -> f64 {
        boxes
            .iter()
            .skip(row * items_per_row)
            .take(items_per_row)
            .fold(0.0, |acc, b| jsmath::max(acc, b.height))
    };
    let get_max_width_per_col = |target_col: usize| -> f64 {
        let mut max_width = 0.0;
        for (index, b) in boxes.iter().enumerate() {
            if index % items_per_row == target_col {
                max_width = jsmath::max(max_width, b.width);
            }
        }
        max_width
    };

    let mut res_elements = Vec::new();
    let mut col_offset_x = 0.0;
    let mut row_offset_y = 0.0;
    let mut max_height_curr_row = 0.0;
    let mut col = 0;
    let mut row = 0;
    for (index, (elements, b)) in items.iter().zip(&boxes).enumerate() {
        if index != 0 && index % items_per_row == 0 {
            row_offset_y += max_height_curr_row + PADDING;
            col_offset_x = 0.0;
            col = 0;
            row += 1;
        }
        if col == 0 {
            max_height_curr_row = get_max_height_per_row(row);
        }
        let max_width_curr_col = get_max_width_per_col(col);
        let offset_center_x = (max_width_curr_col - b.width) / 2.0;
        let offset_center_y = (max_height_curr_row - b.height) / 2.0;
        for element in elements.iter() {
            let mut element = element.clone();
            element.x = element.x + col_offset_x + offset_center_x - b.min_x;
            element.y = element.y + row_offset_y + offset_center_y - b.min_y;
            res_elements.push(element);
        }
        col_offset_x += max_width_curr_col + PADDING;
        col += 1;
    }
    res_elements
}

/// `actionAddToLibrary.perform` (`actions/actionAddToLibrary.ts`): a new
/// unpublished item, `{id, status, elements, created}`, holding deep copies
/// of the selected elements with their bound text and frame children
/// (`getSelectedElements({includeBoundTextElement, includeElementsInFrames})`),
/// put first in `library_items`. Returns the new item's id.
///
/// Fails, changing nothing, if the selection holds an element of a type in
/// [`LIBRARY_DISABLED_TYPES`].
///
/// DEVIATION: an empty selection is [`LibraryError::NothingSelected`];
/// upstream would add an empty item (its UI never offers the action then).
pub fn add_to_library(
    library_items: &mut Vec<LibraryItem>,
    elements: &[Element],
    selected_element_ids: &std::collections::BTreeSet<String>,
    env: &mut dyn Env,
) -> Result<String, LibraryError> {
    let selected: Vec<&Element> = get_selected_elements(
        elements,
        selected_element_ids,
        SelectedElementsOpts {
            include_bound_text_element: true,
            include_elements_in_frames: true,
        },
    )
    .into_iter()
    .map(|i| &elements[i])
    .collect();
    for disabled in LIBRARY_DISABLED_TYPES {
        if selected.iter().any(|e| e.type_name() == disabled) {
            return Err(LibraryError::DisabledType(disabled.to_owned()));
        }
    }
    if selected.is_empty() {
        return Err(LibraryError::NothingSelected);
    }
    let id = env.random_id();
    let mut props = JsonMap::new();
    props.insert("id".into(), Value::String(id.clone()));
    props.insert("status".into(), Value::String(STATUS_UNPUBLISHED.into()));
    props.insert("created".into(), Value::from(env.now_ms()));
    // deepCopyElement
    let elements = selected.into_iter().cloned().collect();
    library_items.insert(0, LibraryItem::new(elements, props, 2));
    Ok(id)
}

/// Inserts library items into the scene as clicking them in the web app's
/// library menu does:
/// - `LibraryMenuItems.getInsertedElements`: each item's elements are
///   duplicated on their own (`duplicateElements({type: "everything",
///   randomizeSeed: true, preserveFrameChildrenOrder: true})`), so ids and
///   bindings stay within each item even when items share ids (#6465);
/// - `distributeLibraryItemsOnSquareGrid`;
/// - `App.onInsertElements` → `addElementsFromPasteOrLibrary({position:
///   "center", files: null})`, i.e. [`paste_elements_with_context`] centred
///   on (`scene_x`, `scene_y`) with new seeds. The app passes the
///   viewport's centre; dropping items at a point does the same at that
///   point.
///
/// Returns the ids of the inserted elements. The caller commits the change
/// as one undo step (`store.scheduleCapture()`), selects them except frame
/// children (`excludeElementsInFramesFromSelection`) and switches to the
/// selection tool.
#[allow(clippy::too_many_arguments)]
pub fn insert_library_items(
    elements: &mut Vec<Element>,
    library_items: &[&LibraryItem],
    scene_x: f64,
    scene_y: f64,
    grid_size: Option<f64>,
    ctx: &HitTestContext,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<Vec<String>, OrderKeyError> {
    let duplicated: Vec<Vec<Element>> = library_items
        .iter()
        .map(|item| {
            duplicate_elements(
                &item.elements,
                DuplicateKind::Everything {
                    preserve_frame_children_order: true,
                },
                &DuplicateOptions {
                    randomize_seed: true,
                    overrides: None,
                },
                env,
            )
            .into_duplicated_elements()
        })
        .collect();
    let lists: Vec<&[Element]> = duplicated.iter().map(Vec::as_slice).collect();
    let distributed = distribute_on_square_grid(&lists);
    if distributed.is_empty() {
        return Ok(Vec::new());
    }
    let pasted: Vec<Value> = distributed.iter().map(Element::to_json).collect();
    paste_elements_with_context(
        elements,
        &pasted,
        scene_x,
        scene_y,
        PasteOptions {
            grid_size,
            retain_seed: false,
            preserve_frame_children_order: false,
        },
        ctx,
        m,
        env,
    )
}
