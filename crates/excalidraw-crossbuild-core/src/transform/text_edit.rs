//! Committing what was typed into a text element. Port of the element
//! updates of the text editor: `handleTextWysiwyg`'s `updateElement`,
//! `onChange` and `onSubmit` (`packages/excalidraw/components/App.text.ts`)
//! and `handleSubmit` (`packages/excalidraw/wysiwyg/textWysiwyg.tsx`).
//!
//! The editor calls [`text_edit_change`] on every change of the text and
//! [`commit_text_edit`] when editing ends. Both take `max_width`: the
//! widest a free, auto-sized text may grow before it wraps (upstream's
//! `getMaxTextWidth`, which depends on the viewport; `None` for no limit).
//!
//! A text created inside a container (double-click on a shape) only needs
//! its `containerId` set: the commit adds it to the container's
//! `boundElements`, as upstream's `handleSubmit` does. Creating the text
//! element (`newTextElement`) is not part of this module.

use serde_json::Value;

use crate::env::Env;
use crate::fractional_index::sync_invalid_indices;
use crate::geometry::type_checks::{
    get_bound_text_element_id, get_container_element, is_arrow_element, is_bindable_element,
    ElementsMap,
};
use crate::geometry::update_bound_elements;
use crate::model::{BoundElement, BoundElementType, Element};
use crate::mutate::bump_version;
use crate::text::sticky_note::{get_sticky_note_layout, StickyNoteLayoutOpts};
use crate::text::unicode::js_trim;
use crate::text::{redraw_text_bounding_box, refresh_text_dimensions, TextMeasurer};

use super::bound_text::OriginalContainerCache;
use super::sticky::is_sticky_note;
use super::update::{bound_elements_json, mutate, new_element_with, set_bound_elements, Updates};

/// What [`commit_text_edit`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextCommit {
    /// The text was empty (whitespace only), so the element was deleted.
    pub is_deleted: bool,
}

/// `updateElement(nextOriginalText, isDeleted)` in `handleTextWysiwyg`
/// (`App.text.ts`): sets the text's `originalText`, re-wraps and re-measures
/// it (`refreshTextDimensions`, which also keeps it anchored by its
/// alignment), and for a sticky note's label lays out the note.
pub fn update_text_element(
    elements: &mut [Element],
    text_id: &str,
    next_original_text: &str,
    is_deleted: bool,
    max_width: Option<f64>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    // `scene.getElement`: deleted elements included
    let all = ElementsMap::new(elements);
    let Some(latest) = all.get(text_id) else {
        return;
    };
    // deleted from under the edit: the submit doesn't bring it back
    if latest.text().is_none() || latest.is_deleted {
        return;
    }
    let latest_id = latest.id.clone();

    let container = get_container_element(latest, all);
    let sticky_container_id = container
        .filter(|c| is_sticky_note(c))
        .map(|c| c.id.clone());
    // sticky notes: the fit owns both the label and the note geometry
    let sticky_layout = container.filter(|c| is_sticky_note(c)).map(|c| {
        get_sticky_note_layout(
            c,
            Some(latest),
            &StickyNoteLayoutOpts {
                original_text: Some(next_original_text.to_owned()),
                ..Default::default()
            },
            m,
        )
    });

    // `scene.replaceAllElements(elements.map(...))`: the updates are
    // computed against the elements as they were
    let snapshot = elements.to_vec();
    let snapshot_map = ElementsMap::new(&snapshot);
    for (i, element) in elements.iter_mut().enumerate() {
        if let (Some(layout), Some(sticky_id)) = (&sticky_layout, &sticky_container_id) {
            if &element.id == sticky_id && is_sticky_note(element) {
                let c = &layout.container;
                let updates = Updates::new()
                    .num("x", c.x)
                    .num("y", c.y)
                    .num("width", c.width)
                    .num("height", c.height)
                    .num("baseHeight", c.base_height);
                new_element_with(element, env, &updates, false);
                continue;
            }
        }
        if element.id != latest_id || element.text().is_none() {
            continue;
        }
        let mut updates = Updates::new()
            .str("originalText", next_original_text)
            .bool("isDeleted", is_deleted);
        if let Some(t) = sticky_layout.as_ref().and_then(|l| l.text.as_ref()) {
            updates = updates
                .str("text", &t.text)
                .num("fontSize", t.font_size)
                .num("baseFontSize", t.base_font_size)
                .num("width", t.width)
                .num("height", t.height)
                .num("x", t.x)
                .num("y", t.y)
                .num("angle", t.angle);
        } else {
            let original = &snapshot[i];
            let container = get_container_element(original, snapshot_map);
            if let Some(d) = refresh_text_dimensions(
                original,
                container,
                &snapshot,
                Some(next_original_text),
                max_width,
                m,
            ) {
                updates = updates.str("text", &d.text);
                if let Some(auto_resize) = d.auto_resize {
                    updates = updates.bool("autoResize", auto_resize);
                }
                updates = updates
                    .num("x", d.x)
                    .num("y", d.y)
                    .num("width", d.width)
                    .num("height", d.height);
            }
        }
        new_element_with(element, env, &updates, false);
    }
    // DEVIATION: upstream throws on an invalid order; ignored here
    let _ = sync_invalid_indices(elements, env);

    if let Some(sticky_id) = sticky_container_id {
        // the note may have grown or shrunk — arrows bound to it must follow
        if ElementsMap::non_deleted(elements).get(&sticky_id).is_some() {
            update_bound_elements(elements, &sticky_id, None, m, env);
        }
    }
}

/// The editor's `onChange(nextOriginalText)` (`App.text.ts`): updates the
/// text and keeps arrows bound to it attached.
pub fn text_edit_change(
    elements: &mut [Element],
    text_id: &str,
    next_original_text: &str,
    max_width: Option<f64>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    update_text_element(
        elements,
        text_id,
        next_original_text,
        false,
        max_width,
        m,
        env,
    );
    if ElementsMap::non_deleted(elements).get(text_id).is_some() {
        update_bound_elements(elements, text_id, None, m, env);
    }
}

/// The persisted part of the text editor's `updateWysiwygStyle`
/// (`wysiwyg/textWysiwyg.tsx`), which runs after every change while a bound
/// text is edited: the container (not arrows or sticky notes) grows to fit
/// the text, or shrinks back toward its height when editing began, and
/// arrows bound to it follow. Call after [`text_edit_change`].
///
/// DEVIATION: upstream refreshes the cached original height when the
/// editor's font changed mid-edit (`textPropertiesUpdated`, DOM state); a
/// headless editor has no such state, so the cached height is kept.
pub fn text_edit_fit_container(
    elements: &mut [Element],
    text_id: &str,
    cache: &mut OriginalContainerCache,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    let Some(text) = map.get(text_id) else { return };
    if text.text().and_then(|t| t.container_id.as_ref()).is_none() {
        return;
    }
    let Some(container) =
        crate::text::get_container_element(text, elements).filter(|c| !c.is_deleted)
    else {
        return;
    };
    // isArrowElement (arrow labels never resize the arrow); sticky notes have their own fit
    if matches!(
        container.data,
        crate::model::ElementData::Arrow(_) | crate::model::ElementData::StickyNote { .. }
    ) {
        return;
    }
    let container_id = container.id.clone();
    let height = text.height;
    let max_height = crate::text::get_bound_text_max_height(container, text);
    let original_height = match cache.get(&container_id) {
        Some(h) => h,
        None => {
            cache.update(&container_id, container.height);
            container.height
        }
    };
    let grow = height > max_height;
    let shrink = container.height > original_height && height < max_height;
    if !(grow || shrink) {
        return;
    }
    let target =
        crate::text::compute_container_dimension_for_bound_text(height, container.type_name());
    let Some(ci) = elements.iter().position(|e| e.id == container_id) else {
        return;
    };
    mutate(
        &mut elements[ci],
        env,
        &Updates::new().num("height", target),
    );
    update_bound_elements(elements, &container_id, None, m, env);
}

/// Ends editing with `next_original_text`: the editor's `handleSubmit`
/// (`textWysiwyg.tsx`), then `onSubmit` (`App.text.ts`).
///
/// - A text in a container gets (or, when emptied, loses) its entry in the
///   container's `boundElements`, and is laid out in it, growing it if
///   needed (recorded in `cache`).
/// - The text is updated as by [`update_text_element`]; if it is empty
///   (whitespace only) it is deleted, and the bindings that referred to it
///   are removed (`fixBindingsAfterDeletion`).
#[allow(clippy::too_many_arguments)]
pub fn commit_text_edit(
    elements: &mut [Element],
    text_id: &str,
    next_original_text: &str,
    max_width: Option<f64>,
    cache: &mut OriginalContainerCache,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> TextCommit {
    let is_deleted = js_trim(next_original_text).is_empty();
    // the element as the edit knew it (upstream: as when editing started)
    let element = ElementsMap::new(elements).get(text_id).cloned();

    // handleSubmit
    let all = ElementsMap::new(elements);
    let container_id = all
        .get(text_id)
        .filter(|t| !t.is_deleted)
        .and_then(|t| get_container_element(t, ElementsMap::non_deleted(elements)))
        .map(|c| c.id.clone());
    if let Some(container_id) = container_id {
        let ci = ElementsMap::non_deleted(elements)
            .index_of(&container_id)
            .expect("found above");
        if !is_deleted {
            let bound_text_id = get_bound_text_element_id(&elements[ci]);
            if bound_text_id != Some(text_id) {
                let mut list = elements[ci].bound_elements.clone().unwrap_or_default();
                list.push(BoundElement {
                    id: text_id.to_owned(),
                    kind: BoundElementType::Text,
                });
                mutate(
                    &mut elements[ci],
                    env,
                    &Updates::new().set("boundElements", bound_elements_json(&list)),
                );
            } else if is_arrow_element(&elements[ci]) {
                // updating an arrow label may change bounds, prevent stale cache:
                bump_version(&mut elements[ci], env, None);
            }
        } else {
            let list = elements[ci].bound_elements.as_ref().map(|l| {
                l.iter()
                    .filter(|b| b.kind != BoundElementType::Text)
                    .cloned()
                    .collect()
            });
            set_bound_elements(&mut elements[ci], env, list);
        }

        let height_before = elements[ci].height;
        redraw_text_bounding_box(elements, text_id, Some(&container_id), m, env);
        if let Some(ci) = ElementsMap::non_deleted(elements).index_of(&container_id) {
            if !is_arrow_element(&elements[ci]) && elements[ci].height != height_before {
                cache.update(&container_id, elements[ci].height);
            }
        }
    }

    // onSubmit
    update_text_element(
        elements,
        text_id,
        next_original_text,
        is_deleted,
        max_width,
        m,
        env,
    );
    if is_deleted {
        if let Some(element) = element {
            fix_bindings_after_deletion(elements, &element, env);
        }
    }
    TextCommit { is_deleted }
}

/// The binding properties `bindableElementsVisitor` (`binding.ts`) visits:
/// `(property, id of the element it points to)`.
fn bindable_element_ids(element: &Element) -> Vec<(&'static str, String)> {
    let mut ids = Vec::new();
    if let Some(frame_id) = element.frame_id.as_ref().filter(|f| !f.is_empty()) {
        ids.push(("frameId", frame_id.clone()));
    }
    if let Some(container_id) = element.text().and_then(|t| t.container_id.clone()) {
        ids.push(("containerId", container_id));
    }
    if is_arrow_element(element) {
        if let Some(l) = element.linear() {
            if let Some(b) = &l.start_binding {
                ids.push(("startBinding", b.element_id.clone()));
            }
            if let Some(b) = &l.end_binding {
                ids.push(("endBinding", b.element_id.clone()));
            }
        }
    }
    ids
}

/// `fixBindingsAfterDeletion(sceneElements, [deleted])` (`binding.ts`):
/// removes the deleted element from the `boundElements` of what it was
/// bound to (`BoundElement.unbindAffected`), and the bindings of the
/// elements bound to it (`BindableElement.unbindAffected`). Only
/// non-deleted elements are updated.
pub fn fix_bindings_after_deletion(elements: &mut [Element], deleted: &Element, env: &mut dyn Env) {
    // BoundElement.unbindAffected
    for (_, id) in bindable_element_ids(deleted) {
        let Some(bi) = ElementsMap::non_deleted(elements).index_of(&id) else {
            continue;
        };
        if !is_bindable_element(&elements[bi], true) {
            continue;
        }
        let entries: Vec<String> = elements[bi]
            .bound_elements
            .as_ref()
            .map(|l| l.iter().map(|b| b.id.clone()).collect())
            .unwrap_or_default();
        for entry in entries {
            if entry == deleted.id {
                let list = elements[bi]
                    .bound_elements
                    .as_ref()
                    .map(|l| l.iter().filter(|b| b.id != deleted.id).cloned().collect());
                match list {
                    Some(l) => set_bound_elements(&mut elements[bi], env, Some(l)),
                    None => {
                        mutate(
                            &mut elements[bi],
                            env,
                            &Updates::new().null("boundElements"),
                        );
                    }
                }
            }
        }
    }

    // BindableElement.unbindAffected
    if !is_bindable_element(deleted, true) {
        return;
    }
    let bound: Vec<String> = deleted
        .bound_elements
        .as_ref()
        .map(|l| l.iter().map(|b| b.id.clone()).collect())
        .unwrap_or_default();
    for id in bound {
        let Some(bi) = ElementsMap::non_deleted(elements).index_of(&id) else {
            continue;
        };
        for (property, target) in bindable_element_ids(&elements[bi]) {
            if target == deleted.id {
                mutate(
                    &mut elements[bi],
                    env,
                    &Updates::new().set(property, Value::Null),
                );
            }
        }
    }
}
