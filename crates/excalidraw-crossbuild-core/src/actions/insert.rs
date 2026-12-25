//! Adding elements to a scene with fractional indices that fit their place:
//! `Scene.insertElementsAtIndex` / `Scene.insertElement`
//! (`packages/element/src/Scene.ts`), `App.insertNewElements` /
//! `App.insertNewElement`, and pasting (`App.addElementsFromPasteOrLibrary`
//! with `AppDuplicate.duplicateAtSceneCoords`).

use std::collections::HashSet;

use serde_json::Value;

use super::duplicate::{duplicate_elements, DuplicateKind, DuplicateOptions};
use super::frame::{add_elements_to_frame, get_frame_children_insertion_index};
use crate::env::Env;
use crate::fractional_index::{sync_invalid_indices, sync_moved_indices, OrderKeyError};
use crate::geometry::bounds::{get_common_bounds, get_grid_point};
use crate::geometry::frame::{
    filter_elements_eligible_as_frame_children, get_top_layer_frame_at_scene_coords,
    HitTestContext, TopLayerFrameOptions,
};
use crate::model::Element;
use crate::mutate::mutate_element;
use crate::restore::{restore_elements, RestoreOptions};
use crate::text::measurements::TextMeasurer;

/// `scene.replaceAllElements(elements)`: what committing new elements to the
/// scene does to them, `syncInvalidIndices`.
pub fn replace_all_elements(
    elements: &mut [Element],
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    sync_invalid_indices(elements, env)
}

/// `Scene.insertElementsAtIndex(elements, index)`: inserts `new_elements`
/// at `index` (`None`: at the end, i.e. on top), gives them indices between
/// their neighbours (`syncMovedIndices`), then commits
/// ([`replace_all_elements`]).
pub fn insert_elements_at_index(
    elements: &mut Vec<Element>,
    new_elements: Vec<Element>,
    index: Option<usize>,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    if new_elements.is_empty() {
        return Ok(());
    }
    let index = index.unwrap_or(elements.len()).min(elements.len());
    let moved: HashSet<String> = new_elements.iter().map(|e| e.id.clone()).collect();
    let tail = elements.split_off(index);
    elements.extend(new_elements);
    elements.extend(tail);
    sync_moved_indices(elements, &moved, env)?;
    replace_all_elements(elements, env)
}

/// `Scene.insertElement(element)`: on top of the scene.
pub fn insert_element(
    elements: &mut Vec<Element>,
    element: Element,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    insert_elements_at_index(elements, vec![element], None, env)
}

/// `App.insertNewElements(elements)`: inserts runs of elements with the
/// same `frameId` above their frame's children (just below the frame if it
/// has none), other runs on top.
pub fn insert_new_elements(
    elements: &mut Vec<Element>,
    new_elements: Vec<Element>,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    let mut chunked: Vec<Vec<Element>> = Vec::new();
    for element in new_elements {
        match chunked.last_mut() {
            Some(chunk) if chunk[0].frame_id == element.frame_id => chunk.push(element),
            _ => chunked.push(vec![element]),
        }
    }
    for chunk in chunked {
        let insertion_index = match chunk[0].frame_id.as_deref().filter(|f| !f.is_empty()) {
            Some(frame_id) => get_frame_children_insertion_index(elements, frame_id),
            None => None,
        };
        insert_elements_at_index(elements, chunk, insertion_index, env)?;
    }
    Ok(())
}

/// `App.insertNewElement(element)` (the frame highlight it also sets is UI).
pub fn insert_new_element(
    elements: &mut Vec<Element>,
    element: Element,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    insert_new_elements(elements, vec![element], env)
}

/// Options of [`paste_elements`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PasteOptions {
    /// `app.getEffectiveGridSize()`: the grid size if grid mode is on.
    pub grid_size: Option<f64>,
    /// Keep the pasted elements' seeds (library items do).
    pub retain_seed: bool,
    pub preserve_frame_children_order: bool,
}

/// `App.addElementsFromPasteOrLibrary({elements, position})`: restores the
/// pasted elements (`restoreElements(elements, null, {deleteInvisibleElements:
/// true})`), positions them so `(scene_x, scene_y)` is offset from their
/// top-left corner by half their size (snapped to the grid, as
/// `duplicateAtSceneCoords` does), duplicates them (new ids, groups and
/// bindings remapped, new seeds unless `retain_seed`), appends them on top
/// with fresh indices, adds those that overlap the frame under the paste
/// position to it (`getTopLayerFrameAtSceneCoords`,
/// `filterElementsEligibleAsFrameChildren`, `addElementsToFrame`) and
/// commits. Returns the ids of the pasted elements.
///
/// The frame is found with the hit tests of an editor at zoom 1 with
/// nothing selected ([`HitTestContext::default`]); see
/// [`paste_elements_with_context`]. `props.onDuplicate` (host veto) and the
/// image-file bookkeeping are UI.
pub fn paste_elements(
    elements: &mut Vec<Element>,
    pasted: &[Value],
    scene_x: f64,
    scene_y: f64,
    opts: PasteOptions,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<Vec<String>, OrderKeyError> {
    paste_elements_with_context(
        elements,
        pasted,
        scene_x,
        scene_y,
        opts,
        &HitTestContext::default(),
        m,
        env,
    )
}

/// [`paste_elements`] with the editor state the frame under the paste
/// position is hit-tested with (zoom, selection).
#[allow(clippy::too_many_arguments)]
pub fn paste_elements_with_context(
    elements: &mut Vec<Element>,
    pasted: &[Value],
    scene_x: f64,
    scene_y: f64,
    opts: PasteOptions,
    ctx: &HitTestContext,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<Vec<String>, OrderKeyError> {
    let restore_opts = RestoreOptions {
        refresh_dimensions: false,
        repair_bindings: false,
        delete_invisible_elements: true,
    };
    let mut restored = restore_elements(pasted, None, restore_opts, m, env);

    // AppDuplicate.duplicateAtSceneCoords
    let [min_x, min_y, max_x, max_y] = get_common_bounds(&restored, None);
    let elements_center_x = (min_x - max_x).abs() / 2.0;
    let elements_center_y = (min_y - max_y).abs() / 2.0;
    let dx = scene_x - elements_center_x;
    let dy = scene_y - elements_center_y;
    let [grid_x, grid_y] = get_grid_point(dx, dy, opts.grid_size);

    for element in &mut restored {
        let x = element.x + grid_x - min_x;
        let y = element.y + grid_y - min_y;
        // newElementWith
        mutate_element(element, env, |e| {
            e.x = x;
            e.y = y;
        });
    }

    let duplication = duplicate_elements(
        &restored,
        DuplicateKind::Everything {
            preserve_frame_children_order: opts.preserve_frame_children_order,
        },
        &DuplicateOptions {
            randomize_seed: !opts.retain_seed,
            overrides: None,
        },
        env,
    );
    let duplicated_ids = duplication.duplicated_ids.clone();
    let moved: HashSet<String> = duplicated_ids.iter().cloned().collect();
    let duplicated_elements = duplication.into_duplicated_elements();

    // resolved on the scene before the paste
    let top_layer_frame = get_top_layer_frame_at_scene_coords(
        elements,
        [scene_x, scene_y],
        TopLayerFrameOptions::default(),
        ctx,
    )
    .map(|i| elements[i].clone());
    let eligible_ids: Vec<String> = match &top_layer_frame {
        Some(frame) => filter_elements_eligible_as_frame_children(&duplicated_elements, frame)
            .into_iter()
            .map(|i| duplicated_elements[i].id.clone())
            .collect(),
        None => Vec::new(),
    };

    elements.extend(duplicated_elements);
    sync_moved_indices(elements, &moved, env)?;
    if let Some(frame) = top_layer_frame {
        add_elements_to_frame(elements, &eligible_ids, &frame.id, env);
    }
    replace_all_elements(elements, env)?;
    Ok(duplicated_ids)
}
